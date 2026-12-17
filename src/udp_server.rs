//! Server side of the UDP remote interface, shared by `sender` and `relay`.

use crate::remote_interface::{Frame, MTU, Reply, SendWindow};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::time::{Instant, MissedTickBehavior, interval};
use udp_stream::UdpStream;

/// How often unconfirmed frames go out again (and the most a new frame waits).
const SEND_INTERVAL: Duration = Duration::from_millis(10);
/// Clients ack or ping at least once a second; drop one that goes quiet.
const CLIENT_TIMEOUT: Duration = Duration::from_secs(5);

/// Streams frames to one client until it disconnects.
pub async fn serve<T: Clone>(
    mut socket: UdpStream,
    addr: SocketAddr,
    mut rx: broadcast::Receiver<T>,
    to_frame: fn(&T) -> Frame,
) {
    let mut window = SendWindow::default();
    let mut buffer = [0u8; 2 * MTU];
    let mut last_heard = Instant::now();
    let mut tick = interval(SEND_INTERVAL);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);

    loop {
        let datagram = tokio::select! {
            item = rx.recv() => match item {
                Ok(item) => {
                    let full = window.push(to_frame(&item));
                    if full.is_some() {
                        tick.reset();
                    }
                    full
                }
                Err(RecvError::Lagged(n)) => {
                    eprintln!("UDP client {} fell behind, skipped {} frames", addr, n);
                    None
                }
                Err(RecvError::Closed) => break,
            },
            read = socket.read(&mut buffer) => match read {
                Ok(n) => {
                    last_heard = Instant::now();
                    // The hello and ping messages don't decode, and need no action
                    if let Ok(Reply::Ack { count, hashes }) = bitcode::decode(&buffer[..n]) {
                        window.ack(count, &hashes);
                    }
                    None
                }
                Err(_) => break,
            },
            _ = tick.tick() => {
                if last_heard.elapsed() > CLIENT_TIMEOUT {
                    break;
                }
                window.datagram()
            }
        };

        if let Some(datagram) = datagram {
            if let Err(e) = socket.write(&datagram).await {
                println!("{}", e);
                break;
            }
        }
    }
    println!("UDP client {} disconnected", addr);
}
