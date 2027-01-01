use crate::store::TableStore;

pub mod bus_dispatcher;
pub use bus_dispatcher::BusDispatcher;

pub mod parquet_dispatcher;
pub use parquet_dispatcher::ParquetDispatcher;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub enum DataInterfaceType {
    Parquet { file: String }, // Must be invoked with special dispatcher
    CanDump { file: String },
    UdpMessage { ip: String, port: String },
    TcpMessage { ip: String, port: String },
    Socket { name: String },
    Peak { name: String },
    TcpRow { ip: String, port: String }, // No implementation yet
    None,
}

impl Default for DataInterfaceType {
    fn default() -> Self {
        DataInterfaceType::CanDump {
            file: String::new(),
        }
    }
}

impl std::fmt::Display for DataInterfaceType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DataInterfaceType::Parquet { file } | DataInterfaceType::CanDump { file } => {
                write!(f, "{}", file)
            }
            DataInterfaceType::Socket { name } | DataInterfaceType::Peak { name } => {
                write!(f, "{}", name)
            }
            DataInterfaceType::TcpMessage { ip, port }
            | DataInterfaceType::UdpMessage { ip, port }
            | DataInterfaceType::TcpRow { ip, port } => write!(f, "{}:{}", ip, port),
            DataInterfaceType::None => write!(f, "none"),
        }
    }
}

pub trait Dispatcher {
    fn store(&self) -> TableStore; // cheap clone_ref handle
    fn add_interface(&mut self, interface: DataInterfaceType); // combine sources
    fn interfaces(&self) -> Vec<DataInterfaceType>;
    fn drop_interface(&mut self, index: usize) -> DataInterfaceType;
    fn run(&mut self);
}
