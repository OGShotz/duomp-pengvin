//! Linux: what goes between the mod in the game and `duomp-net`, the program that has the internet. Each message is
//! its length, one byte for its kind and the rest; numbers go lowest byte first.
use std::io::{self, Read, Write};

use crate::link::{Id, MOST_PLAYERS, Seat, Status};

const MOST: usize = 1 << 16;

#[derive(Clone, Debug, PartialEq)]
pub enum ToNet {
    Host(String),
    Join(String),
    Out(Vec<u8>),
    One(Id, Vec<u8>),
    World(Vec<u8>),
    NewCode,
    Kick(Seat),
}

pub enum FromNet {
    Status(Box<Status>),
    Packet(Id, Vec<u8>),
    Log(String),
}

fn put(to: &mut impl Write, kind: u8, parts: &[&[u8]]) -> io::Result<()> {
    let n = 1 + parts.iter().map(|p| p.len()).sum::<usize>();
    if n > MOST {
        return Err(io::Error::other("too long a message"));
    }
    let mut all = Vec::with_capacity(4 + n);
    all.extend((n as u32).to_le_bytes());
    all.push(kind);
    parts.iter().for_each(|p| all.extend(*p));
    to.write_all(&all)
}

fn get(from: &mut impl Read) -> io::Result<(u8, Vec<u8>)> {
    let mut n = [0; 4];
    from.read_exact(&mut n)?;
    let n = u32::from_le_bytes(n) as usize;
    if n == 0 || n > MOST {
        return Err(io::Error::other("a message of a strange length"));
    }
    let mut all = vec![0; n];
    from.read_exact(&mut all)?;
    let kind = all.remove(0);
    Ok((kind, all))
}

fn strange<T>(what: Option<T>) -> io::Result<T> {
    what.ok_or_else(|| io::Error::other("a message nobody knows"))
}

impl ToNet {
    pub fn write(&self, to: &mut impl Write) -> io::Result<()> {
        match self {
            ToNet::Host(s) => put(to, 0, &[s.as_bytes()]),
            ToNet::Join(s) => put(to, 1, &[s.as_bytes()]),
            ToNet::Out(p) => put(to, 2, &[p]),
            ToNet::One(id, p) => put(to, 3, &[&[*id], p]),
            ToNet::World(p) => put(to, 4, &[p]),
            ToNet::NewCode => put(to, 5, &[]),
            ToNet::Kick(s) => put(to, 6, &[&[s.id], &s.serial.to_le_bytes()]),
        }
    }
    pub fn read(from: &mut impl Read) -> io::Result<ToNet> {
        let (kind, mut b) = get(from)?;
        let text = |b: Vec<u8>| String::from_utf8(b).map_err(io::Error::other);
        Ok(match (kind, b.len()) {
            (0, _) => ToNet::Host(text(b)?),
            (1, _) => ToNet::Join(text(b)?),
            (2, _) => ToNet::Out(b),
            (3, 1..) => ToNet::One(b.remove(0), b),
            (4, _) => ToNet::World(b),
            (5, 0) => ToNet::NewCode,
            (6, 3) => ToNet::Kick(Seat { id: b[0], serial: u16::from_le_bytes([b[1], b[2]]) }),
            _ => return strange(None),
        })
    }
}

const ROUTES: [&str; 3] = ["", "direct", "through a relay"];

pub fn status_bytes(s: &Status) -> Vec<u8> {
    let mut b = Vec::new();
    let text = |b: &mut Vec<u8>, t: Option<&str>| {
        b.push(t.is_some().into());
        let t = t.unwrap_or("");
        b.extend((t.len() as u16).to_le_bytes());
        b.extend(t.as_bytes());
    };
    text(&mut b, Some(&s.text));
    text(&mut b, s.code.as_deref());
    text(&mut b, s.moved.as_deref());
    b.extend([s.connected.into(), s.failed.into(), ROUTES.iter().position(|r| *r == s.route).unwrap_or(0) as u8, s.me]);
    b.extend(s.ping_ms.unwrap_or(u32::MAX).to_le_bytes());
    b.extend(s.relayed.to_le_bytes());
    b.extend(s.refused.to_le_bytes());
    b.push(s.primary.unwrap_or(u8::MAX));
    b.extend(s.able.map(u8::from));
    b.push(s.players.len() as u8);
    s.players.iter().for_each(|p| {
        b.push(p.id);
        b.extend(p.serial.to_le_bytes());
    });
    b
}

fn status(mut b: &[u8]) -> Option<Status> {
    fn take<const N: usize>(b: &mut &[u8]) -> Option<[u8; N]> {
        let (head, rest) = b.split_first_chunk::<N>()?;
        *b = rest;
        Some(*head)
    }
    fn text(b: &mut &[u8]) -> Option<Option<String>> {
        let [is, lo, hi] = take::<3>(b)?;
        let (t, rest) = b.split_at_checked(u16::from_le_bytes([lo, hi]).into())?;
        *b = rest;
        Some((is != 0).then(|| String::from_utf8_lossy(t).into_owned()))
    }
    let b = &mut b;
    let (said, code, moved) = (text(b)??, text(b)?, text(b)?);
    let [connected, failed, route, me] = take::<4>(b)?;
    let ping = u32::from_le_bytes(take(b)?);
    let (relayed, refused) = (u64::from_le_bytes(take(b)?), u64::from_le_bytes(take(b)?));
    let [primary] = take::<1>(b)?;
    let able = take::<MOST_PLAYERS>(b)?.map(|a| a != 0);
    let [n] = take::<1>(b)?;
    let players = (0..n).map(|_| take::<3>(b).map(|[id, lo, hi]| Seat { id, serial: u16::from_le_bytes([lo, hi]) })).collect::<Option<Vec<_>>>()?;
    Some(Status {
        text: said, code, connected: connected != 0, route: ROUTES.get(usize::from(route))?, ping_ms: (ping != u32::MAX).then_some(ping), failed: failed != 0,
        me, players, primary: (primary != u8::MAX).then_some(primary), able, relayed, refused, moved,
    })
}

impl FromNet {
    pub fn status(to: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
        put(to, 0, &[bytes])
    }
    pub fn packet(to: &mut impl Write, from: Id, p: &[u8]) -> io::Result<()> {
        put(to, 1, &[&[from], p])
    }
    pub fn log(to: &mut impl Write, line: &str) -> io::Result<()> {
        put(to, 2, &[line.as_bytes()])
    }
    pub fn read(from: &mut impl Read) -> io::Result<FromNet> {
        let (kind, mut b) = get(from)?;
        Ok(match (kind, b.len()) {
            (0, _) => FromNet::Status(Box::new(strange(status(&b))?)),
            (1, 1..) => FromNet::Packet(b.remove(0), b),
            (2, _) => FromNet::Log(String::from_utf8_lossy(&b).into_owned()),
            _ => return strange(None),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_sent_is_what_arrives() {
        let all = [ToNet::Host("/a/b".into()), ToNet::Join("CODE".into()), ToNet::Out(vec![1, 2]), ToNet::One(3, vec![4]), ToNet::World(vec![]), ToNet::NewCode, ToNet::Kick(Seat { id: 2, serial: 700 })];
        let mut b = Vec::new();
        all.iter().for_each(|m| m.write(&mut b).unwrap());
        let mut from = &b[..];
        for m in &all {
            assert_eq!(&ToNet::read(&mut from).unwrap(), m);
        }
        assert!(from.is_empty() && ToNet::read(&mut from).is_err());
        assert!(ToNet::read(&mut &[1u8, 0, 0, 0, 77][..]).is_err() && ToNet::read(&mut &[255u8; 8][..]).is_err());
    }

    #[test]
    fn a_status_arrives_whole() {
        let s = Status {
            text: "Connected".into(), code: Some("ABC".into()), connected: true, route: "direct", ping_ms: Some(31), failed: false, me: 2,
            players: vec![Seat { id: 0, serial: 1 }, Seat { id: 2, serial: 300 }], primary: Some(2), able: [true, false, true, false, false, false],
            relayed: 1 << 40, refused: 5, moved: None,
        };
        let mut b = Vec::new();
        FromNet::status(&mut b, &status_bytes(&s)).unwrap();
        let FromNet::Status(got) = FromNet::read(&mut &b[..]).unwrap() else { panic!() };
        assert_eq!(format!("{got:?}"), format!("{s:?}"));
        assert_eq!(status_bytes(&got), status_bytes(&s));
        let empty = status_bytes(&Status::default());
        assert_eq!(status_bytes(&status(&empty).unwrap()), empty);
        assert!((0..empty.len()).all(|n| status(&empty[..n]).is_none()));
    }
}
