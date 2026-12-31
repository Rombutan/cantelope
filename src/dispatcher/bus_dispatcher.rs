use super::{DataInterfaceType, Dispatcher};
use crate::can_interfaces::{CanFrameData, CanInterface, EndOfInput, Frame};
use crate::store::{Column, GenericColumn, TableStore};
use arrow::datatypes::{DataType, Field, Schema};
use dbc_rs::{Dbc, Message};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::{process, thread, time};

use parquet::arrow::ArrowWriter;
use parquet::file::properties::WriterProperties;

pub const GIT_HASH: &str = env!("GIT_HASH");
pub const BUILD_TIME: &str = env!("BUILD_TIME");

trait FloatExt {
    fn is_nearly(&self, target: f64) -> bool;
}

impl FloatExt for f64 {
    fn is_nearly(&self, target: f64) -> bool {
        (self - target).abs() < f64::EPSILON
    }
}

/// One received frame: time in seconds, raw id, payload.
struct RxFrame {
    timestamp: f64,
    id: u32,
    extended: bool,
    data: Vec<u8>,
}

/// Blocks until the next data frame; None once the input is exhausted (end of file).
fn next_frame(input: &dyn CanInterface, epoch: time::Instant) -> Option<RxFrame> {
    loop {
        match input.parse() {
            Ok(CanFrameData { frame, time }) => {
                return Some(RxFrame {
                    timestamp: time.duration_since(epoch).as_secs_f64(),
                    id: frame.id,
                    extended: frame.extended,
                    data: frame.data,
                });
            }
            Err(e) if e.is::<EndOfInput>() => return None,
            Err(e) => {
                println!("CAN receive error: {}", e);
                thread::sleep(time::Duration::from_millis(1));
            }
        }
    }
}

/// Parses the DBC, or prints where it failed and exits.
fn parse_dbc(dbc_content: &str) -> Dbc {
    match Dbc::parse(dbc_content) {
        Ok(v) => {
            println!("DBC Succesfully parsed!");
            v
        }
        Err(v) => {
            let line: String;
            match v.line() {
                Some(v) => {
                    line = format!("{}", v);
                }
                None => {
                    line = format!("None");
                }
            }
            println!("DBC Parse failed :(\n Line: {}", line);
            use dbc_rs::Error::*;
            match v {
                UnexpectedEof { line: _ } => {
                    println!("  Unexpected EOF");
                }
                Expected { msg, line: _ } => {
                    println!("  {}", msg);
                }
                InvalidChar { char, line: _ } => {
                    println!("  Invalid character: {}", char);
                }
                MaxStrLength { max, line: _ } => {
                    println!("  String exceeds maximum length of {}", max);
                }
                Nodes { msg, line: _ }
                | Signal { msg, line: _ }
                | Receivers { msg, line: _ }
                | Message { msg, line: _ }
                | Version { msg, line: _ } => {
                    println!("  {}", msg);
                }
                Decoding(msg) | Encoding(msg) | Validation(msg) => {
                    println!("  {}", msg);
                }
                Io(msg) => {
                    println!("  {}", msg);
                }
            }
            std::process::exit(78);
        }
    }
}

/// A dispatcher that polls live CAN interfaces (file, socketcan, PCAN, TCP, UDP),
/// decodes frames via DBC, and writes rows into its store. Mirrors the original
/// `data_loop` from main.rs.
pub struct BusDispatcher {
    store: TableStore,
    interfaces: Vec<DataInterfaceType>,
    dbc_content: String,
    cache_ms: f64,
    output_path: String,
    en_ipm: bool,
    socketout: String,
}

impl BusDispatcher {
    pub fn new(store: TableStore, dbc_content: String) -> Self {
        Self {
            store,
            interfaces: Vec::new(),
            dbc_content,
            cache_ms: 0.0,
            output_path: String::new(),
            en_ipm: false,
            socketout: String::new(),
        }
    }

    pub fn with_config(
        mut self,
        cache_ms: f64,
        output_path: String,
        en_ipm: bool,
        socketout: String,
    ) -> Self {
        self.cache_ms = cache_ms;
        self.output_path = output_path;
        self.en_ipm = en_ipm;
        self.socketout = socketout;
        self
    }

    /// Opens a concrete interface from a DataInterfaceType variant.
    fn open_interface(&self, iface_type: &DataInterfaceType) -> Box<dyn CanInterface> {
        match iface_type {
            DataInterfaceType::CanDump { file } => Box::new(
                crate::can_interfaces::filewrap::FileWrapper::new(file)
                    .expect("Failed to open candump file"),
            ),
            #[cfg(feature = "socket")]
            DataInterfaceType::Socket { name } => Box::new(
                crate::can_interfaces::socketwrap::CanWrapper::new(name)
                    .expect("Failed to open CAN socket"),
            ),
            #[cfg(not(feature = "socket"))]
            DataInterfaceType::Socket { .. } => panic!("Socketcan not enabled in this build"),
            #[cfg(feature = "peak-can")]
            DataInterfaceType::Peak { name } => Box::new(
                crate::can_interfaces::peakwrap::CanWrapper::new(name)
                    .expect("Failed to open PCAN interface"),
            ),
            #[cfg(not(feature = "peak-can"))]
            DataInterfaceType::Peak { .. } => panic!("Peak-Can not enabled in this build"),
            DataInterfaceType::TcpMessage { ip, port } => {
                let addr = format!("{}:{}", ip, port);
                Box::new(
                    crate::can_interfaces::tcpwrapper::TcpWrapper::new(&addr)
                        .expect("Failed to open TCP relay"),
                )
            }
            DataInterfaceType::UdpMessage { ip, port } => {
                let addr = format!("{}:{}", ip, port);
                Box::new(
                    crate::can_interfaces::udpwrapper::UdpWrapper::new(&addr)
                        .expect("Failed to open UDP relay"),
                )
            }
            DataInterfaceType::Parquet { .. } => {
                panic!("Parquet must use ParquetDispatcher, not BusDispatcher")
            }
            DataInterfaceType::TcpRow { .. } => {
                panic!("TcpRow interface not implemented yet")
            }
            DataInterfaceType::None => {
                panic!("No interface specified")
            }
        }
    }

    /// Builds the schema, columns, signal map, and nodes from the DBC.
    fn build_schema(&self, dbc: &Dbc) -> Arc<Schema> {
        let mut base_row_size = 0;
        let mut fields: Vec<Field> = Vec::new();
        let mut is_filled: Vec<bool> = Vec::new();

        let mut write_signalmap = self.store.signalmap.write();
        let mut column_names = vec!["Time_ms"];

        fields.push(Field::new("Time_ms", DataType::Float64, false));
        write_signalmap.insert("Time_ms".to_string(), 0);

        self.store
            .write_columns()
            .push(GenericColumn::F64(Column::new()));

        is_filled.push(true);

        let mut nodes: HashMap<String, Vec<Message>> = Default::default();
        for node in dbc.nodes().iter() {
            println!("{}", node);
            if nodes.insert(node.to_string(), vec![]).is_some() {
                panic!("Duplicate node: {}", node);
            }
        }

        let mut index_counter: usize = 0;
        for message in dbc.messages().iter() {
            nodes
                .entry(message.sender().to_string())
                .or_default()
                .push(message.clone());
            for signal in message.signals().iter() {
                index_counter += 1;
                write_signalmap.insert(signal.name().to_string(), index_counter);
                is_filled.push(false);
                column_names.push(signal.name());
                if signal.length() == 1
                    && signal.is_unsigned()
                    && signal.factor().is_nearly(1.0)
                    && signal.offset().is_nearly(0.0)
                {
                    base_row_size += 1;
                    fields.push(Field::new(signal.name(), DataType::Boolean, true));
                    self.store
                        .write_columns()
                        .push(GenericColumn::Bool(Column::new()));
                } else if (signal.factor() % 1.0).is_nearly(1.0) {
                    if signal.min() >= f64::from(i8::MIN) && signal.max() <= f64::from(i8::MAX) {
                        base_row_size += 8;
                        fields.push(Field::new(signal.name(), DataType::Int8, true));
                        self.store
                            .write_columns()
                            .push(GenericColumn::I8(Column::new()));
                    } else if signal.min() >= f64::from(i16::MIN)
                        && signal.max() <= f64::from(i16::MAX)
                    {
                        base_row_size += 16;
                        fields.push(Field::new(signal.name(), DataType::Int16, true));
                        self.store
                            .write_columns()
                            .push(GenericColumn::I16(Column::new()));
                    } else if signal.min() >= f64::from(i32::MIN)
                        && signal.max() <= f64::from(i32::MAX)
                    {
                        base_row_size += 32;
                        fields.push(Field::new(signal.name(), DataType::Int32, true));
                        self.store
                            .write_columns()
                            .push(GenericColumn::I32(Column::new()));
                    } else {
                        base_row_size += 64;
                        fields.push(Field::new(signal.name(), DataType::Int64, true));
                        self.store
                            .write_columns()
                            .push(GenericColumn::I64(Column::new()));
                    }
                } else {
                    if signal.min() >= f64::from(f32::MIN) && signal.max() <= f64::from(f32::MAX) {
                        base_row_size += 32;
                        fields.push(Field::new(signal.name(), DataType::Float32, true));
                        self.store
                            .write_columns()
                            .push(GenericColumn::F32(Column::new()));
                    } else {
                        base_row_size += 64;
                        fields.push(Field::new(signal.name(), DataType::Float64, true));
                        self.store
                            .write_columns()
                            .push(GenericColumn::F64(Column::new()));
                    }
                }
            }
        }

        let mut _nodes = self.store.nodes.write();
        *_nodes = nodes;
        drop(_nodes);

        drop(write_signalmap);
        println!("\nBasis row size: {} bits", base_row_size);

        let schema = Arc::new(Schema::new(fields));
        println!("Schema created");

        // Store is_filled for later use in run()
        // We'll recreate it in run() since we can't easily pass it through
        schema
    }

    /// Runs the main polling loop, decoding frames and writing to the store.
    fn run_loop(&mut self, dbc: &Dbc, schema: Arc<Schema>) {
        let epoch = time::Instant::now();

        let mut inputs: Vec<Box<dyn CanInterface>> = Vec::new();
        for iface_type in &self.interfaces {
            inputs.push(self.open_interface(iface_type));
        }

        if inputs.is_empty() {
            eprintln!("BusDispatcher: no interfaces configured");
            return;
        }

        // For now, only support single input (matching original behavior)
        let input = inputs.into_iter().next().unwrap();

        #[cfg(feature = "socket")]
        let outsocket = if self.socketout.is_empty() {
            None
        } else {
            Some(Box::new(
                crate::can_interfaces::socketwrap::CanWrapper::new(&self.socketout)
                    .expect("Failed to open output CAN socket"),
            ) as Box<dyn CanInterface>)
        };

        let exit = Arc::new(AtomicBool::new(false));
        let ex = exit.clone();

        let time_start = next_frame(&*input, epoch).map_or(0.0, |f| f.timestamp);

        ctrlc::set_handler(move || {
            println!("\nShutdown signal received...");
            ex.store(true, Ordering::SeqCst);
            thread::sleep(time::Duration::from_millis(200));
            process::exit(1);
        })
        .expect("Error setting Ctrl-C handler");

        let mut num_chunks = 1;
        let mut last_time_ms: f64 = 0.0;
        let mut is_filled: Vec<bool> = vec![false; schema.fields().len()];
        is_filled[0] = true;

        while !exit.load(Ordering::SeqCst) {
            let rx = next_frame(&*input, epoch);
            if rx.is_none() {
                exit.store(true, Ordering::SeqCst);
            }
            if let Some(RxFrame {
                timestamp,
                id,
                extended,
                data,
            }) = rx
            {
                #[cfg(feature = "socket")]
                {
                    if let Some(socket) = &outsocket {
                        socket.send(&Frame {
                            id,
                            extended,
                            data: data.clone(),
                        });
                    }
                }

                last_time_ms = (timestamp - time_start) * 1000.0;

                match dbc.decode(id, &data, false) {
                    Ok(decoded) => {
                        let mut write_col = self.store.write_columns();
                        for signal in decoded.iter() {
                            let index = self
                                .store
                                .signalmap
                                .read()
                                .get(signal.name)
                                .expect("Schema, map, or column vector poisoned")
                                .clone();
                            if is_filled.len() <= index {
                                println!(
                                    "Signal out of range: {} at index: {}",
                                    signal.name, index
                                );
                            }
                            if !is_filled[index] {
                                match &mut write_col[index] {
                                    GenericColumn::Bool(c) => {
                                        c.push(Some(signal.value.is_nearly(1.0)))
                                    }
                                    GenericColumn::I8(c) => c.push(Some(signal.value as i8)),
                                    GenericColumn::I32(c) => c.push(Some(signal.value as i32)),
                                    GenericColumn::I64(c) => c.push(Some(signal.value as i64)),
                                    GenericColumn::F32(c) => c.push(Some(signal.value as f32)),
                                    GenericColumn::F64(c) => c.push(Some(signal.value)),
                                    _ => {}
                                }
                                is_filled[index] = true;
                            }
                        }
                    }
                    Err(e) => println!("Signal: {} Data: {:02x?}  Error: {}", id, &data, e),
                }
            }
            let relative_time_rcv = last_time_ms;

            if relative_time_rcv > (&self.cache_ms * f64::from(num_chunks))
                || exit.load(Ordering::SeqCst)
            {
                num_chunks += 1;

                let mut write_cols = self.store.write_columns();
                is_filled[0] = true;
                match &mut write_cols[0] {
                    GenericColumn::F64(c) => c.push(Some(relative_time_rcv)),
                    _ => {}
                }

                for (index, value) in is_filled.iter().enumerate() {
                    if !value {
                        write_cols[index].push_null();
                    }
                }

                self.store.set_ready();

                is_filled.fill(false);

                if num_chunks % 250 == 0 {
                    print!("\rRow #{}", num_chunks);
                    io::stdout().flush().unwrap();
                }
            }
            {
                let mut sends = self.store.sends.write();
                sends.retain_mut(|send_msg| {
                    let values: Vec<(&str, f64)> = send_msg
                        .content
                        .iter()
                        .map(|(name, value)| (&**name, *value))
                        .collect();
                    let id = dbc.messages().find(&send_msg.name).unwrap().id();
                    let extended = dbc.messages().find(&send_msg.name).unwrap().is_extended();
                    if let Ok(payload) = dbc.encode(id, &values, extended) {
                        input.send(&Frame {
                            id,
                            extended,
                            data: payload.to_vec(),
                        });
                    } else {
                        println!("some kinda encoding error");
                    }

                    if send_msg.repeat <= 1 {
                        false
                    } else {
                        send_msg.repeat -= 1;
                        true
                    }
                });
            }
        }
        println!("");

        if self.en_ipm && !self.output_path.is_empty() {
            print!("Writing Out Stored Data");
            let dbc_sha = format!("{:x}", Sha256::digest(self.dbc_content.as_bytes()));
            let props = WriterProperties::builder()
                .set_compression(parquet::basic::Compression::SNAPPY)
                .set_created_by(format!(
                    "cantelope (github.com/rombutan/cantelope) hash: {}, build: {}, with dbc: {}, hash: {}",
                    GIT_HASH, BUILD_TIME, "", dbc_sha
                ))
                .build();
            let mut writer = ArrowWriter::try_new(
                File::create(&self.output_path).unwrap(),
                schema.clone(),
                Some(props),
            )
            .unwrap();

            while let Some(batch) = self.store.next_record_batch(1000, schema.clone()) {
                writer.write(&batch).unwrap();
                print!(".");
            }
            println!("");
            println!("Done!");
            writer.close().unwrap();
        }
    }
}

impl Dispatcher for BusDispatcher {
    fn store(&self) -> TableStore {
        self.store.clone_ref()
    }

    fn add_interface(&mut self, interface: DataInterfaceType) {
        self.interfaces.push(interface);
    }

    fn interfaces(&self) -> Vec<DataInterfaceType> {
        self.interfaces.clone()
    }

    fn drop_interface(&mut self, index: usize) -> DataInterfaceType {
        self.interfaces.remove(index)
    }

    fn run(&mut self) {
        let dbc = parse_dbc(&self.dbc_content);
        let schema = self.build_schema(&dbc);
        self.run_loop(&dbc, schema);
    }
}
