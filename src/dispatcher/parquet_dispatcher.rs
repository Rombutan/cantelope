use super::{DataInterfaceType, Dispatcher};
use crate::store::{GenericColumn, TableStore};
use arrow::datatypes::Schema;
use dbc_rs::{Dbc, Message};
use parking_lot::RwLockWriteGuard;
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use std::collections::HashMap;
use std::fs::File;
use std::sync::Arc;

/// Node that holds every signal when loading parquet (there is no DBC to say who sends what).
const PARQUET_NODE: &str = "VECTOR_XXX";

fn is_dbc_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Messages grouped by the node that sends them (used by plot).
fn build_nodes(dbc: &Dbc) -> HashMap<String, Vec<Message>> {
    let mut nodes: HashMap<String, Vec<Message>> = Default::default();
    for node in dbc.nodes().iter() {
        if nodes.insert(node.to_string(), vec![]).is_some() {
            panic!("Duplicate node: {}", node);
        }
    }
    for message in dbc.messages().iter() {
        nodes
            .entry(message.sender().to_string())
            .or_default()
            .push(message.clone());
    }
    nodes
}

/// One placeholder node containing a one-signal message per parquet column, so the signal
/// tables still have something to show. The messages come from a throwaway in-memory DBC
/// (not the user's DBC file); they can't be sent or decoded.
fn placeholder_nodes(signal_names: &[String]) -> HashMap<String, Vec<Message>> {
    let mut text = format!("VERSION \"\"\n\nNS_ :\n\nBS_:\n\nBU_: {PARQUET_NODE}\n\n");
    let mut id: u32 = 0;
    for name in signal_names.iter().filter(|n| is_dbc_identifier(n)) {
        id += 1;
        text.push_str(&format!(
            "BO_ {} {name}: 1 {PARQUET_NODE}\n SG_ {name} : 0|1@1+ (1,0) [0|1] \"\" Vector__XXX\n\n",
            id | 0x8000_0000 // extended, so there's no 2047 message limit
        ));
    }

    match Dbc::parse(&text) {
        Ok(dbc) => build_nodes(&dbc),
        Err(e) => {
            println!("Could not build placeholder signal list: {:?}", e);
            HashMap::from([(PARQUET_NODE.to_string(), vec![])])
        }
    }
}

/// Reads an entire parquet file into the store, replacing whatever columns it held.
pub fn load_parquet(
    file: File,
    cols: &mut RwLockWriteGuard<'_, Vec<GenericColumn>>,
) -> Result<Arc<Schema>, Box<dyn std::error::Error>> {
    let builder = ParquetRecordBatchReaderBuilder::try_new(file)?;
    let schema = builder.schema().clone();
    let reader = builder.build()?;

    let mut new_cols = Vec::with_capacity(schema.fields().len());
    for field in schema.fields() {
        new_cols.push(GenericColumn::empty_for(field.data_type()).ok_or_else(|| {
            format!(
                "unsupported parquet column type {:?} for '{}'",
                field.data_type(),
                field.name()
            )
        })?);
    }
    if !matches!(new_cols.first(), Some(GenericColumn::F64(_))) {
        return Err("first parquet column must be the f64 time column".into());
    }

    for batch in reader {
        let batch = batch?;
        for ((col, array), field) in new_cols
            .iter_mut()
            .zip(batch.columns())
            .zip(schema.fields())
        {
            col.append_array(array)
                .map_err(|e| format!("column '{}': {}", field.name(), e))?;
        }
    }

    **cols = new_cols;

    TableStore::recompute_metas(cols);
    Ok(schema)
}

/// A dispatcher that loads an entire parquet file into its store in one shot,
/// rather than polling live interfaces. No DBC is read; every signal is filed
/// under a single placeholder node so the signal tables still have something to show.
pub struct ParquetDispatcher {
    store: TableStore,
    interfaces: Vec<DataInterfaceType>,
}

impl ParquetDispatcher {
    pub fn new(store: TableStore) -> Self {
        Self {
            store,
            interfaces: Vec::new(),
        }
    }

    /// Loads the given parquet file path into the internal store.
    /// Returns the number of rows and signals loaded.
    fn load_file(&self, path: &str) -> Result<(usize, usize), Box<dyn std::error::Error>> {
        let file = File::open(path)?;

        let schema = {
            let mut write_cols = self.store.write_columns();
            load_parquet(file, &mut write_cols)?
        };

        {
            let mut write_signalmap = self.store.signalmap.write();
            write_signalmap.clear();
            for (index, field) in schema.fields().iter().enumerate() {
                write_signalmap.insert(field.name().to_string(), index);
            }
        }

        // Column 0 is the time column, everything after it is a signal.
        let signal_names: Vec<String> = schema
            .fields()
            .iter()
            .skip(1)
            .map(|f| f.name().to_string())
            .collect();
        *self.store.nodes.write() = placeholder_nodes(&signal_names);

        let rows = self.store.read_columns().first().map_or(0, |c| c.len());
        Ok((rows, signal_names.len()))
    }
}

impl Dispatcher for ParquetDispatcher {
    fn store(&self) -> TableStore {
        self.store.clone_ref()
    }

    fn add_interface(&mut self, interface: DataInterfaceType) {
        // Parquet dispatcher only accepts one source; ignore anything after the first.
        if self.interfaces.is_empty() {
            self.interfaces.push(interface);
        }
    }

    fn interfaces(&self) -> Vec<DataInterfaceType> {
        self.interfaces.clone()
    }

    fn drop_interface(&mut self, index: usize) -> DataInterfaceType {
        self.interfaces.remove(index)
    }

    fn run(&mut self) {
        for iface in &self.interfaces {
            if let DataInterfaceType::Parquet { file } = iface {
                match self.load_file(&file) {
                    Ok((rows, signals)) => {
                        println!("Loaded {} rows and {} signals from parquet", rows, signals);
                    }
                    Err(e) => {
                        eprintln!("Could not load parquet file {}: {}", file, e);
                    }
                }
            }
        }
        self.store.set_ready();
    }
}
