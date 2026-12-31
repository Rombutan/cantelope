use crate::store::TableStore;

pub mod bus_dispatcher;
pub use bus_dispatcher::BusDispatcher;

pub mod parquet_dispatcher;
pub use parquet_dispatcher::ParquetDispatcher;

#[derive(Clone)]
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

pub trait Dispatcher {
    fn store(&self) -> TableStore; // cheap clone_ref handle
    fn add_interface(&mut self, interface: DataInterfaceType); // combine sources
    fn interfaces(&self) -> Vec<DataInterfaceType>;
    fn drop_interface(&mut self, index: usize) -> DataInterfaceType;
    fn run(&mut self);
}
