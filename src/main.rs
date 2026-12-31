// Custom data storage helpers
pub mod store;
use store::TableStore;

// Custom argument parsing
pub mod args;
use std::env;

use crate::args::Cli;
use crate::args::{Args, get_file_path_string};
use crate::args::{CanDataInput, UnwrapExt};

use clap::Parser;

mod can_interfaces;
mod remote_interface;

pub mod dispatcher;
use std::fs;
use std::io::Write;

#[cfg(feature = "plot")]
pub mod plot;

#[cfg(feature = "plot")]
use plot::PlotWindow;

#[cfg(not(feature = "plot"))]
pub type DataPoint = (String, f64, f64); // (signal, x, y)

fn main() {
    std::thread::spawn(|| {
        loop {
            std::thread::sleep(std::time::Duration::from_secs(5));
            let deadlocks = parking_lot::deadlock::check_deadlock();
            if deadlocks.is_empty() {
                continue;
            }
            // Write to a file, not the console, in case the console is what's stuck.
            let mut f = std::fs::File::create("deadlock.txt").unwrap();
            for (i, threads) in deadlocks.iter().enumerate() {
                writeln!(f, "Deadlock #{i}").unwrap();
                for t in threads {
                    writeln!(f, "Thread {:?}\n{:#?}", t.thread_id(), t.backtrace()).unwrap();
                }
            }
        }
    });

    let mut start_args: Args;

    if env::args().len() == 1 {
        println!("Missing args, looking for config file");
        let path = get_file_path_string("config file", "cantelope_config", "toml");
        start_args = Cli::args_from_config(path);
    } else {
        start_args = Cli::parse().to_args();
    }

    let parquet_input = matches!(start_args.candatainput, CanDataInput::Parquet);

    if start_args.dbcfile == "".to_string() && !parquet_input {
        start_args.dbcfile = get_file_path_string("DBC file", "CANbus", "dbc")
    }

    let args = start_args;

    let dbc_content = if parquet_input {
        String::new()
    } else {
        fs::read_to_string(&args.dbcfile).unwrap_or_exit("Could not read DBC file")
    };

    let args_en_aux = args.en_aux;

    let store = TableStore::new();
    let data_store = store.clone_ref();
    let args_data_thread = args.clone();

    let handle = std::thread::spawn(move || {
        use dispatcher::{BusDispatcher, DataInterfaceType, Dispatcher, ParquetDispatcher};

        match args_data_thread.candatainput {
            CanDataInput::Parquet => {
                let mut disp = ParquetDispatcher::new(data_store);
                disp.add_interface(DataInterfaceType::Parquet {
                    file: args_data_thread.input.clone(),
                });
                disp.run();
            }
            _ => {
                let mut disp = BusDispatcher::new(data_store, dbc_content).with_config(
                    args_data_thread.cache_ms,
                    args_data_thread.output.clone(),
                    args_data_thread.en_ipm,
                    args_data_thread.socketout.clone(),
                );
                let iface = match args_data_thread.candatainput {
                    CanDataInput::File => DataInterfaceType::CanDump {
                        file: args_data_thread.input.clone(),
                    },
                    CanDataInput::Socket => DataInterfaceType::Socket {
                        name: args_data_thread.input.clone(),
                    },
                    CanDataInput::Peak => DataInterfaceType::Peak {
                        name: args_data_thread.peakbaudrate.clone(),
                    },
                    CanDataInput::TcpRemote => {
                        let (ip, port) = args_data_thread
                            .input
                            .split_once(':')
                            .unwrap_or((args_data_thread.input.as_str(), ""));
                        DataInterfaceType::TcpMessage {
                            ip: ip.to_string(),
                            port: port.to_string(),
                        }
                    }
                    CanDataInput::UdpRemote => {
                        let (ip, port) = args_data_thread
                            .input
                            .split_once(':')
                            .unwrap_or((args_data_thread.input.as_str(), ""));
                        DataInterfaceType::UdpMessage {
                            ip: ip.to_string(),
                            port: port.to_string(),
                        }
                    }
                    CanDataInput::Parquet => unreachable!(),
                };
                disp.add_interface(iface);
                disp.run();
            }
        }
    });

    #[cfg(feature = "plot")]
    {
        if args_en_aux {
            println!("Starting plotting window!");
            _ = PlotWindow::run(store, args);
        }
    }

    #[cfg(not(feature = "end_data_on_close"))]
    let _ = handle.join();
}
