//! A fake Phenom Noir on 127.0.0.1 that behaves like the recorded printer. Tests
//! drive the plugin against this, never against a real printer.

use std::net::UdpSocket;
use std::sync::{Arc, Mutex};
use std::thread;

#[derive(Clone, Default)]
pub struct Behaviour {
    /// Answer `M27` as if a print were running (wording is an assumption).
    pub printing: bool,
    /// Do not answer `M27`.
    pub silent_job: bool,
    /// Refuse `M28`, as without a USB stick (wording is an assumption).
    pub no_stick: bool,
    /// Ignore the nth data packet once (from 0).
    pub lose_packet: Option<usize>,
    /// Store the nth data packet but lose its acknowledgement once.
    pub lose_ack: Option<usize>,
    /// Stop answering from the nth data packet on.
    pub stall_at: Option<usize>,
    /// Save one byte too few.
    pub short_save: bool,
    /// Leave one entry out of the first file list.
    pub lose_list_entry: bool,
}

#[derive(Default)]
pub struct Recorded {
    pub commands: Vec<String>,
    /// (name, contents) on the stick.
    pub files: Vec<(String, Vec<u8>)>,
    pub bad_packets: usize,
}

pub struct FakeNoir {
    pub port: u16,
    pub rec: Arc<Mutex<Recorded>>,
}

impl FakeNoir {
    pub fn start(b: Behaviour) -> Self {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = socket.local_addr().unwrap().port();
        let rec = Arc::new(Mutex::new(Recorded::default()));
        let shared = rec.clone();
        thread::spawn(move || serve(socket, b, shared));
        Self { port, rec }
    }

    pub fn host(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    pub fn commands(&self) -> Vec<String> {
        self.rec.lock().unwrap().commands.clone()
    }
}

fn serve(socket: UdpSocket, b: Behaviour, rec: Arc<Mutex<Recorded>>) {
    let mut open: Option<(String, Vec<u8>)> = None;
    let (mut seen, mut lost, mut ack_lost, mut list_lost) = (0usize, false, false, false);
    let mut buf = [0u8; 2048];
    loop {
        let Ok((n, from)) = socket.recv_from(&mut buf) else { continue };
        let msg = &buf[..n];
        let say = |s: &str| { let _ = socket.send_to(s.as_bytes(), from); };

        if msg.last() == Some(&0x83) {
            let Some((_, data)) = open.as_mut() else { continue };
            let body = &msg[..n - 6];
            let offset = u32::from_le_bytes(msg[n - 6..n - 2].try_into().unwrap()) as usize;
            let xor = msg[..n - 2].iter().fold(0, |x, c| x ^ c);
            if xor != msg[n - 2] || offset > data.len() || body.len() > 1280 {
                rec.lock().unwrap().bad_packets += 1;
                continue;
            }
            if b.stall_at.is_some_and(|s| seen >= s) {
                continue;
            }
            if b.lose_packet == Some(seen) && !lost {
                lost = true;
                continue;
            }
            data.truncate(offset);
            data.extend_from_slice(body);
            if b.lose_ack == Some(seen) && !ack_lost {
                ack_lost = true;
                continue;
            }
            seen += 1;
            say("ok\r\n");
            continue;
        }

        let cmd = String::from_utf8_lossy(msg).to_string();
        rec.lock().unwrap().commands.push(cmd.clone());
        match cmd.split(' ').next().unwrap() {
            "M99999" => say("ok MAC:00:e0:4c:00:00:01 IP:127.0.0.1 VER:V1.4.1 ID:01,00,00,00,10,47,39,33 NAME:CBD\r\n"),
            "M4002" => say("ok V4.4.3-h4_LCDH\n"),
            "M4000" => say("ok B:0/0 X:0.000 Y:0.000 Z:0.000 F:0/0 D:0/0/0 "),
            "M27" if b.silent_job => {}
            "M27" if b.printing => say("SD printing byte 50/200\r\n"),
            "M27" => say("Error:It's not printing now!\r\n"),
            "M20" => {
                let files: Vec<(String, usize)> =
                    rec.lock().unwrap().files.iter().map(|(n, d)| (n.clone(), d.len())).collect();
                say("Begin file list\r\n");
                say("System Volume Information 0\r\n");
                say("._hidden.ctb 4096\r\n");
                for (i, (name, len)) in files.iter().enumerate() {
                    if b.lose_list_entry && !list_lost && i == 0 {
                        list_lost = true;
                        continue;
                    }
                    say(&format!("{name} {len}\r\n"));
                }
                say("End file list\r\n");
                say(&format!("ok L:{}\r\n", files.len() + 2));
            }
            "M28" if b.no_stick => say("Error:no memory\r\n"),
            "M28" => {
                open = Some((cmd[4..].to_string(), Vec::new()));
                say("ok N:0\r\n");
            }
            "M4012" => say(&format!("ok {}/1\r\n", open.as_ref().map_or(0, |(_, d)| d.len()))),
            "M29" => {
                if let Some((name, mut data)) = open.take() {
                    if b.short_save {
                        data.pop();
                    }
                    say(&format!("Done saving file!\r\n// {name}\r\n"));
                    rec.lock().unwrap().files.push((name, data));
                }
                say("ok N:0\r\n");
            }
            _ => say("Error:unknown\r\n"),
        }
    }
}
