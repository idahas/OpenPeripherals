//! OpenRGB SDK protocol 0, loopback only. No profiles or server configuration are changed.
use super::Device;
use std::{
    io::{self, Read, Write},
    net::{SocketAddr, TcpStream},
    time::Duration,
};

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (data, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(data)
    }
    fn count(&mut self) -> Option<usize> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?) as usize)
    }
    fn text(&mut self) -> Option<String> {
        let len = self.count()?;
        Some(
            String::from_utf8_lossy(self.take(len)?)
                .trim_end_matches('\0')
                .to_owned(),
        )
    }
}
fn parse(data: &[u8]) -> Option<(String, String, usize)> {
    let mut r = Reader(data);
    if u32::from_le_bytes(r.take(4)?.try_into().ok()?) as usize != data.len() {
        return None;
    }
    r.take(4)?;
    let name = r.text()?;
    r.text()?;
    r.text()?;
    let serial = r.text()?;
    let location = r.text()?;
    let modes = r.count()?;
    r.take(4)?;
    for _ in 0..modes {
        r.text()?;
        r.take(36)?;
        let colors = r.count()?;
        r.take(colors * 4)?;
    }
    for _ in 0..r.count()? {
        r.text()?;
        r.take(16)?;
        let matrix = r.count()?;
        r.take(matrix)?;
    }
    let count = r.count()?;
    if !(1..=8192).contains(&count) {
        return None;
    }
    for _ in 0..count {
        r.text()?;
        r.take(4)?;
    }
    if r.count()? != count || r.0.len() != count * 4 || name.is_empty() {
        return None;
    }
    Some((format!("{name:?}:{location:?}:{serial:?}"), name, count))
}
fn connect() -> io::Result<TcpStream> {
    let socket = TcpStream::connect_timeout(
        &SocketAddr::from(([127, 0, 0, 1], 6742)),
        Duration::from_millis(450),
    )?;
    socket.set_read_timeout(Some(Duration::from_millis(900)))?;
    socket.set_write_timeout(Some(Duration::from_millis(900)))?;
    Ok(socket)
}
fn send(s: &mut TcpStream, i: u32, packet: u32, payload: &[u8]) -> io::Result<()> {
    s.write_all(b"ORGB")?;
    for value in [i, packet, payload.len() as u32] {
        s.write_all(&value.to_le_bytes())?
    }
    s.write_all(payload)
}
fn request(s: &mut TcpStream, i: u32, p: u32) -> io::Result<Vec<u8>> {
    send(s, i, p, &[])?;
    let mut h = [0; 16];
    s.read_exact(&mut h)?;
    let size = u32::from_le_bytes(h[12..].try_into().unwrap()) as usize;
    if &h[..4] != b"ORGB"
        || h[4..8] != i.to_le_bytes()
        || h[8..12] != p.to_le_bytes()
        || size > 2_097_152
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut data = vec![0; size];
    s.read_exact(&mut data)?;
    Ok(data)
}
fn controllers(s: &mut TcpStream) -> io::Result<Vec<(Device, u32, usize)>> {
    let n = u32::from_le_bytes(
        request(s, 0, 0)?
            .try_into()
            .map_err(|_| io::ErrorKind::InvalidData)?,
    );
    let mut out = vec![];
    for i in 0..n.min(128) {
        if let Some((id, name, count)) = parse(&request(s, i, 1)?) {
            out.push((
                super::device(format!("orgb:{i}:{id}"), "RGB", format!("{name} · OpenRGB")),
                i,
                count,
            ));
        }
    }
    Ok(out)
}
pub fn list() -> Vec<Device> {
    connect()
        .and_then(|mut s| controllers(&mut s))
        .unwrap_or_default()
        .into_iter()
        .map(|x| x.0)
        .collect()
}
fn frame(n: usize, color: [u8; 3], rainbow: bool, level: u8) -> Vec<u8> {
    let mut data = ((6 + 4 * n) as u32).to_le_bytes().to_vec();
    data.extend((n as u16).to_le_bytes());
    for i in 0..n {
        let rgb = if rainbow {
            let p = i * 1536 / n;
            let t = p as u8;
            match p / 256 {
                0 => [255, t, 0],
                1 => [255 - t, 255, 0],
                2 => [0, 255, t],
                3 => [0, 255 - t, 255],
                4 => [t, 0, 255],
                _ => [255, 0, 255 - t],
            }
        } else {
            color
        };
        data.extend(super::scale(rgb, level));
        data.push(0)
    }
    data
}
pub fn set(id: &str, color: [u8; 3], rainbow: bool, level: u8) -> Result<(), String> {
    let mut s = connect().map_err(|_| "Start the OpenRGB SDK server on port 6742.")?;
    let (_, i, n) = controllers(&mut s)
        .map_err(|_| "OpenRGB did not answer.")?
        .into_iter()
        .find(|x| x.0.id == id)
        .ok_or("Device changed. Refresh and select again.")?;
    if rainbow && n < 2 {
        return Err("A rainbow needs at least two LEDs. Pick a solid color.".into());
    }
    send(&mut s, i, 1100, &[])
        .and_then(|_| send(&mut s, i, 1050, &frame(n, color, rainbow, level)))
        .map_err(|e| e.to_string())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_layout() {
        let mut p = vec![0; 8];
        p.extend([2, 0, b'A', 0]);
        p.extend([0; 8]);
        p.extend([0; 8]);
        p.extend([1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0]);
        let size = p.len() as u32;
        p[..4].copy_from_slice(&size.to_le_bytes());
        assert_eq!(parse(&p).unwrap().2, 1);
        for i in 0..p.len() {
            assert!(parse(&p[..i]).is_none())
        }
    }
    #[test]
    fn loopback_sdk_discovers_and_sets_direct_leds() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            for id in [0u32, 1, 1100, 1050] {
                let mut header = [0; 16];
                socket.read_exact(&mut header).unwrap();
                assert_eq!(&header[..4], b"ORGB");
                assert_eq!(header[8..12], id.to_le_bytes());
                let mut data =
                    vec![0; u32::from_le_bytes(header[12..].try_into().unwrap()) as usize];
                socket.read_exact(&mut data).unwrap();
                match id {
                    0 => send(&mut socket, 0, 0, &1u32.to_le_bytes()).unwrap(),
                    1 => {
                        let mut p = vec![0; 8];
                        p.extend([4, 0, b'F', b'a', b'n', 0]);
                        for _ in 0..4 {
                            p.extend([1, 0, 0]);
                        }
                        p.extend([1, 0, 0, 0, 0, 0, 1, 0, 0]);
                        p.extend([0; 38]);
                        p.extend([1, 0, 1, 0, 0]);
                        p.extend([0; 18]);
                        p.extend([1, 0, 1, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0]);
                        let length = (p.len() as u32).to_le_bytes();
                        p[..4].copy_from_slice(&length);
                        send(&mut socket, 0, 1, &p).unwrap()
                    }
                    1100 => assert!(data.is_empty()),
                    _ => assert_eq!(data, [10, 0, 0, 0, 1, 0, 50, 20, 10, 0]),
                }
            }
        });
        let result = controllers(&mut client).unwrap();
        assert_eq!(result[0].0.name, "Fan · OpenRGB");
        send(&mut client, 0, 1100, &[]).unwrap();
        send(
            &mut client,
            0,
            1050,
            &frame(result[0].2, [100, 40, 20], false, 50),
        )
        .unwrap();
        server.join().unwrap();
    }
    #[test]
    fn rgb_order() {
        assert_eq!(
            frame(1, [20, 10, 5], false, 100),
            [10, 0, 0, 0, 1, 0, 20, 10, 5, 0]
        );
        assert_eq!(
            frame(3, [0; 3], true, 100)[6..],
            [255, 0, 0, 0, 0, 255, 0, 0, 0, 0, 255, 0]
        );
    }
}
