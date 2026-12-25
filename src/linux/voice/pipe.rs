//! What goes between the mod in the game and `duomp-voice`: a kind, how long the rest is, and the rest.
use std::io::{Error, ErrorKind, Read, Result, Write};

use super::{News, Talk, To};

const MOST: usize = 1024;

fn put(out: &mut impl Write, kind: u8, rest: &[&[u8]]) -> Result<()> {
    let rest = rest.concat();
    out.write_all(&[&[kind][..], &(rest.len() as u16).to_le_bytes(), &rest].concat())
}
fn take(from: &mut impl Read) -> Result<(u8, Vec<u8>)> {
    let mut head = [0; 3];
    from.read_exact(&mut head)?;
    let n = usize::from(u16::from_le_bytes([head[1], head[2]]));
    if n > MOST {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut rest = vec![0; n];
    from.read_exact(&mut rest)?;
    Ok((head[0], rest))
}
fn odd() -> Error {
    ErrorKind::InvalidData.into()
}

pub fn write_to(out: &mut impl Write, m: &To) -> Result<()> {
    match m {
        To::Talk(t) => put(out, 1, &[&[*t as u8]]),
        To::Frame(who, number, bytes) => put(out, 2, &[&[*who], &number.to_le_bytes(), bytes]),
        To::Loud(who, [l, r]) => put(out, 3, &[&[*who], &l.to_le_bytes(), &r.to_le_bytes()]),
    }
}
pub fn read_to(from: &mut impl Read) -> Result<To> {
    let (kind, rest) = take(from)?;
    let four = |at: usize| rest.get(at..at + 4).map(|b| [b[0], b[1], b[2], b[3]]).ok_or_else(odd);
    Ok(match (kind, rest.first()) {
        (1, Some(0)) => To::Talk(Talk::No),
        (1, Some(1)) => To::Talk(Talk::Yes),
        (1, Some(2)) => To::Talk(Talk::Open),
        (2, Some(who)) => To::Frame(*who, u32::from_le_bytes(four(1)?), rest[5..].to_vec()),
        (3, Some(who)) => To::Loud(*who, [f32::from_le_bytes(four(1)?), f32::from_le_bytes(four(5)?)]),
        _ => return Err(odd()),
    })
}

pub fn write_news(out: &mut impl Write, m: &News) -> Result<()> {
    match m {
        News::Frame(bytes) => put(out, 1, &[bytes]),
        News::NoMic => put(out, 2, &[]),
        News::NoSpeakers => put(out, 3, &[]),
        News::Level(l) => put(out, 4, &[&l.to_le_bytes()]),
    }
}
pub fn read_news(from: &mut impl Read) -> Result<News> {
    Ok(match take(from)? {
        (1, bytes) => News::Frame(bytes),
        (2, _) => News::NoMic,
        (3, _) => News::NoSpeakers,
        (4, l) => News::Level(f32::from_le_bytes(l.try_into().map_err(|_| odd())?)),
        _ => return Err(odd()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_comes_over_as_it_was_and_half_of_it_is_an_error() {
        let to = [To::Talk(Talk::No), To::Talk(Talk::Yes), To::Talk(Talk::Open), To::Frame(3, 0xFFFF_FF01, vec![7; 200]), To::Loud(5, [0.25, 1.5])];
        let mut b = Vec::new();
        to.iter().for_each(|m| write_to(&mut b, m).unwrap());
        let mut from = &b[..];
        to.iter().for_each(|m| assert_eq!(read_to(&mut from).unwrap(), *m));
        assert!(read_to(&mut from).is_err());
        let news = [News::Frame(vec![1, 2, 3]), News::NoMic, News::NoSpeakers, News::Level(0.25)];
        let mut b = Vec::new();
        news.iter().for_each(|m| write_news(&mut b, m).unwrap());
        let mut from = &b[..];
        news.iter().for_each(|m| assert_eq!(read_news(&mut from).unwrap(), *m));
        for bad in [&[2u8, 3, 0, 1, 2, 3][..], &[3, 1, 0, 1], &[1, 0, 0], &[1, 1, 0, 9], &[9, 0, 0], &[2, 255, 255, 0]] {
            assert!(read_to(&mut &bad[..]).is_err(), "{bad:?}");
        }
    }
}
