use super::{CanFrameData, CanInterface, Frame};
use crate::remote_interface::{self, Data, MTU, Message, Receiver, Reply, can_parts};
use socket2::{Domain, Protocol, Socket, Type};
use std::collections::VecDeque;
use std::io::{self, ErrorKind};
use std::net::{SocketAddr, UdpSocket};
use std::sync::Mutex;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const LOCAL_ADDR: &str = "0.0.0.0:1534";
const RX_TIMEOUT: Duration = Duration::from_secs(1);
const RETRY_DELAY: Duration = Duration::from_millis(500);

// SocketCAN's extended-frame flag and 29-bit id mask
const EFF_FLAG: u32 = 0x8000_0000;
const EFF_MASK: u32 = 0x1FFF_FFFF;

/// A frame further behind than this means the sender's clock jumped.
const MAX_LAG: Duration = Duration::from_secs(5);

#[derive(Default)]
struct State {
    receiver: Receiver,
    queue: VecDeque<CanFrameData>,
    /// A sender timestamp and the local `Instant` it corresponds to.
    clock: Option<(f64, Instant)>,
}

/// Maps a sender timestamp onto a local `Instant`, so that frames batched into
/// one datagram (or resent) keep the spacing they were captured with.
fn local_time((t0, i0): (f64, Instant), timestamp: f64) -> Option<Instant> {
    let offset = Duration::try_from_secs_f64((timestamp - t0).abs()).ok()?;
    if timestamp >= t0 {
        i0.checked_add(offset)
    } else {
        i0.checked_sub(offset)
    }
}

impl State {
    fn queue_frames(&mut self, frames: Vec<remote_interface::Frame>) {
        let Some(newest) = frames.last().map(|f| f.timestamp) else {
            return;
        };
        let now = Instant::now();

        // Re-anchor if the newest frame would land in the future or far in the past
        let anchor = match self.clock {
            Some(clock)
                if local_time(clock, newest)
                    .is_some_and(|t| t <= now && now - t < MAX_LAG) =>
            {
                clock
            }
            _ => (newest, now),
        };
        self.clock = Some(anchor);

        for frame in frames {
            // receive() has already panicked on anything but CAN data
            let Data::CanData(bytes) = &frame.data else {
                continue;
            };
            let Some((id, extended, data)) = can_parts(bytes) else {
                eprintln!("Ignoring {}-byte CAN record", bytes.len());
                continue;
            };
            self.queue.push_back(CanFrameData {
                frame: Frame {
                    id,
                    extended,
                    data: data.to_vec(),
                },
                time: local_time(anchor, frame.timestamp).unwrap_or(now),
            });
        }
    }
}

pub struct UdpWrapper {
    socket: UdpSocket,
    state: Mutex<State>,
}

impl UdpWrapper {
    /// Binds the local port, connects to the relay and sends the hello message.
    fn open(addr: &str) -> io::Result<UdpSocket> {
        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        #[cfg(not(windows))]
        {
            socket.set_reuse_address(true)?;
            socket.set_reuse_port(true)?;
        }
        let local: SocketAddr = LOCAL_ADDR
            .parse()
            .map_err(|e| io::Error::new(ErrorKind::InvalidInput, e))?;
        socket.bind(&local.into())?;

        let socket: UdpSocket = socket.into();
        socket.set_read_timeout(Some(RX_TIMEOUT))?;
        socket.connect(addr)?;
        socket.send(b"Please connecto bro")?;
        Ok(socket)
    }
}

impl CanInterface for UdpWrapper {
    /// For UDP, the `interface` string is the relay address, e.g. "192.168.1.10:5000".
    fn new(interface: &str) -> Option<Self> {
        let socket = Self::open(interface)
            .map_err(|e| eprintln!("UDP setup failed: {}", e))
            .ok()?;
        Some(Self {
            socket,
            state: Mutex::new(State::default()),
        })
    }

    /// Returns the next frame, receiving and acknowledging datagrams as needed.
    /// Pings the relay every second of silence so it knows we're still listening.
    fn parse(&self) -> Result<CanFrameData, Box<dyn std::error::Error>> {
        // Larger than MTU, so oversized datagrams fail to decode
        let mut buffer = [0u8; 2 * MTU];
        let mut state = self.state.lock().map_err(|_| "UDP state lock poisoned")?;

        loop {
            if let Some(frame) = state.queue.pop_front() {
                return Ok(frame);
            }

            match self.socket.recv(&mut buffer) {
                Ok(n) => match state.receiver.receive(&buffer[..n]) {
                    Ok((frames, acks)) => {
                        for ack in acks {
                            if let Err(e) = self.socket.send(&ack) {
                                eprintln!("Failed to ack: {}", e);
                            }
                        }
                        state.queue_frames(frames);
                    }
                    Err(e) => eprintln!("Ignoring {}-byte datagram: {}", n, e),
                },
                Err(e) => match e.kind() {
                    // Timeout (WouldBlock on Unix, TimedOut on Windows)
                    ErrorKind::WouldBlock | ErrorKind::TimedOut => {
                        if let Err(e) = self.socket.send(b"timeout-ping") {
                            eprintln!("Failed to ping relay: {}", e);
                        }
                    }
                    // The relay isn't listening yet (ICMP port unreachable): wait and retry
                    ErrorKind::ConnectionRefused | ErrorKind::ConnectionReset => sleep(RETRY_DELAY),
                    ErrorKind::Interrupted => continue,
                    _ => return Err(e.into()),
                },
            }
        }
    }

    /// Sends a frame upstream, once and unacknowledged.
    fn send(&self, frame: &Frame) {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);

        let out = Reply::Frames(Message {
            count: 0,
            frames: vec![remote_interface::Frame::can(
                timestamp,
                frame.id,
                frame.extended,
                &frame.data,
            )],
        });

        if let Err(e) = self.socket.send(&bitcode::encode(&out)) {
            eprintln!("UDP send failed: {}", e);
        }
    }
}
