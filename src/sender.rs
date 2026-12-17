use bytemuck::{Pod, Zeroable};
use std::env;
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::broadcast;
use udp_stream::UdpListener;
use udp_stream::UdpStream;

#[allow(dead_code)] // only the SocketCAN wrapper is used here
mod can_interfaces;
mod remote_interface;
mod udp_server;
use can_interfaces::socketwrap::CanWrapper;
use can_interfaces::{CanFrameData, CanInterface};

// SocketCAN's extended-frame flag, as used on the wire
const EFF_FLAG: u32 = 0x8000_0000;

// 1. Define the binary structure
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct CanFrame {
    timestamp: f64, // 8 bytes
    id: u32,        // 4 bytes
    _pad: u32,      // 4 bytes padding
    data: [u8; 8],  // 8 bytes
} // Total = 24 bytes

fn to_remote(&(frame, len): &(CanFrame, usize)) -> remote_interface::Frame {
    remote_interface::Frame::can(
        frame.timestamp,
        frame.id,
        frame.id & EFF_FLAG != 0,
        &frame.data[..len],
    )
}

enum NetworkServer {
    Tcp(TcpListener),
    Udp(UdpListener),
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().collect();
    if args.len() != 4 {
        eprintln!(
            "Usage: {} <can_interfaces_comma_separated> -t|-u <local_listen_port>",
            args[0]
        );
        return Ok(());
    }

    // Split the comma-separated string into individual interface names
    let can_interfaces: Vec<String> = args[1]
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    if can_interfaces.is_empty() {
        eprintln!("Error: No valid CAN interfaces provided.");
        return Ok(());
    }

    let netmode = args[2].clone();
    let local_port = format!("0.0.0.0:{}", args[3]);

    // 2. Broadcast channel for CanFrame
    let (tx, _) = broadcast::channel::<(CanFrame, usize)>(100);

    // 3. Spawn a polling task for EACH specified CAN interface
    for can_interface in can_interfaces {
        let tx_can = tx.clone();
        tokio::task::spawn_blocking(move || {
            let Some(cansocket) = CanWrapper::new(&can_interface) else {
                return; // new() has already printed why
            };

            println!("Polling CAN: {}", can_interface);
            loop {
                let CanFrameData { frame, .. } = match cansocket.parse() {
                    Ok(frame) => frame,
                    Err(e) => {
                        eprintln!("CAN ({}) parse error: {}", can_interface, e);
                        continue;
                    }
                };
                let mut data = [0u8; 8];
                let len = frame.data.len().min(8);
                data[..len].copy_from_slice(&frame.data[..len]);

                let wire = CanFrame {
                    timestamp: SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_secs_f64())
                        .unwrap_or(0.0),
                    id: if frame.extended {
                        frame.id | EFF_FLAG
                    } else {
                        frame.id
                    },
                    _pad: 0,
                    data,
                };
                if tx_can.receiver_count() > 0 {
                    let _ = tx_can.send((wire, len));
                }
            }
        });
    }

    // 4. Server task
    let server_enum = match netmode.as_str() {
        "-t" => {
            let tlistener = TcpListener::bind(&local_port)?;
            NetworkServer::Tcp(tlistener)
        }
        "-u" => NetworkServer::Udp(
            UdpListener::bind(local_port.parse().expect("Invalid address"))
                .await
                .unwrap(),
        ),
        _ => panic!("Unknown server type: use -t (TCP) or -u (UDP)"),
    };

    println!("Listening on {}", local_port);

    match server_enum {
        NetworkServer::Tcp(listener) => loop {
            let (mut socket, addr): (TcpStream, _) = listener.accept()?;
            let mut rx = tx.subscribe();
            println!("New TCP client at {}", addr);
            tokio::spawn(async move {
                socket.set_nodelay(true).unwrap();
                while let Ok((frame, _)) = rx.recv().await {
                    let bytes = bytemuck::bytes_of(&frame);
                    if socket.write_all(bytes).is_err() {
                        break;
                    }
                }
                println!("TCP client {} disconnected", addr);
            });
        },

        NetworkServer::Udp(listener) => loop {
            let (socket, addr): (UdpStream, _) = listener.accept().await.unwrap();
            println!("New UDP client at {}", addr);
            tokio::spawn(udp_server::serve(socket, addr, tx.subscribe(), to_remote));
        },
    }
}
