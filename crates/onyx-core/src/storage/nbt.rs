use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;

use crate::error::{CoreError, CoreResult};

const MAX_NBT_DEPTH: usize = 64;
const MAX_COLLECTION_LEN: usize = 100_000;

/// Minimal Java Edition big-endian NBT value representation for `level.dat` and `servers.dat`.
#[derive(Debug, Clone, PartialEq)]
pub enum NbtValue {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<u8>),
    String(String),
    List(u8, Vec<NbtValue>),
    Compound(BTreeMap<String, NbtValue>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl NbtValue {
    pub fn as_compound(&self) -> Option<&BTreeMap<String, NbtValue>> {
        match self {
            Self::Compound(map) => Some(map),
            _ => None,
        }
    }

    pub fn as_compound_mut(&mut self) -> Option<&mut BTreeMap<String, NbtValue>> {
        match self {
            Self::Compound(map) => Some(map),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_i8(&self) -> Option<i8> {
        match self {
            Self::Byte(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_i32(&self) -> Option<i32> {
        match self {
            Self::Int(v) => Some(*v),
            Self::Byte(v) => Some(*v as i32),
            Self::Short(v) => Some(*v as i32),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Long(v) => Some(*v),
            Self::Int(v) => Some(*v as i64),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[NbtValue]> {
        match self {
            Self::List(_, items) => Some(items.as_slice()),
            _ => None,
        }
    }

    pub fn tag_id(&self) -> u8 {
        match self {
            Self::Byte(_) => 1,
            Self::Short(_) => 2,
            Self::Int(_) => 3,
            Self::Long(_) => 4,
            Self::Float(_) => 5,
            Self::Double(_) => 6,
            Self::ByteArray(_) => 7,
            Self::String(_) => 8,
            Self::List(_, _) => 9,
            Self::Compound(_) => 10,
            Self::IntArray(_) => 11,
            Self::LongArray(_) => 12,
        }
    }
}

/// Parses an uncompressed NBT root compound (e.g., `servers.dat`).
pub fn read_nbt_raw(bytes: &[u8]) -> CoreResult<BTreeMap<String, NbtValue>> {
    let mut cursor = Cursor::new(bytes);
    let root_tag = read_u8(&mut cursor)?;
    if root_tag != 10 {
        return Err(CoreError::storage(format!(
            "invalid NBT root tag {root_tag}, expected compound (10)"
        )));
    }
    let _root_name = read_string(&mut cursor)?;
    read_compound(&mut cursor, 0)
}

/// Parses a gzip-compressed (or raw fallback) NBT root compound (e.g., `level.dat`).
pub fn read_nbt_auto(bytes: &[u8]) -> CoreResult<BTreeMap<String, NbtValue>> {
    if bytes.len() >= 2 && bytes[0] == 0x1f && bytes[1] == 0x8b {
        let mut decoder = GzDecoder::new(bytes);
        let mut out = Vec::new();
        decoder
            .read_to_end(&mut out)
            .map_err(|err| CoreError::storage(format!("failed to decompress gzipped NBT: {err}")))?;
        read_nbt_raw(&out)
    } else {
        read_nbt_raw(bytes)
    }
}

/// Serializes a root compound to uncompressed big-endian NBT bytes (e.g., `servers.dat`).
pub fn write_nbt_raw(root: &BTreeMap<String, NbtValue>) -> CoreResult<Vec<u8>> {
    let mut out = Vec::new();
    out.push(10); // TAG_Compound
    write_string(&mut out, "")?;
    write_compound(&mut out, root)?;
    Ok(out)
}

/// Serializes a root compound to gzip-compressed big-endian NBT bytes (e.g., `level.dat`).
pub fn write_nbt_gzip(root: &BTreeMap<String, NbtValue>) -> CoreResult<Vec<u8>> {
    let raw = write_nbt_raw(root)?;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(&raw)
        .map_err(|err| CoreError::storage(format!("failed to gzip-compress NBT: {err}")))?;
    encoder
        .finish()
        .map_err(|err| CoreError::storage(format!("failed to finalize gzipped NBT: {err}")))
}

fn read_u8<R: Read>(r: &mut R) -> CoreResult<u8> {
    let mut b = [0u8; 1];
    r.read_exact(&mut b)
        .map_err(|e| CoreError::storage(format!("unexpected EOF in NBT: {e}")))?;
    Ok(b[0])
}

fn read_i16<R: Read>(r: &mut R) -> CoreResult<i16> {
    let mut b = [0u8; 2];
    r.read_exact(&mut b)
        .map_err(|e| CoreError::storage(format!("unexpected EOF in NBT: {e}")))?;
    Ok(i16::from_be_bytes(b))
}

fn read_u16<R: Read>(r: &mut R) -> CoreResult<u16> {
    let mut b = [0u8; 2];
    r.read_exact(&mut b)
        .map_err(|e| CoreError::storage(format!("unexpected EOF in NBT: {e}")))?;
    Ok(u16::from_be_bytes(b))
}

fn read_i32<R: Read>(r: &mut R) -> CoreResult<i32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)
        .map_err(|e| CoreError::storage(format!("unexpected EOF in NBT: {e}")))?;
    Ok(i32::from_be_bytes(b))
}

fn read_i64<R: Read>(r: &mut R) -> CoreResult<i64> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b)
        .map_err(|e| CoreError::storage(format!("unexpected EOF in NBT: {e}")))?;
    Ok(i64::from_be_bytes(b))
}

fn read_string<R: Read>(r: &mut R) -> CoreResult<String> {
    let len = read_u16(r)? as usize;
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf)
        .map_err(|e| CoreError::storage(format!("unexpected EOF reading NBT string: {e}")))?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn read_compound<R: Read>(r: &mut R, depth: usize) -> CoreResult<BTreeMap<String, NbtValue>> {
    if depth > MAX_NBT_DEPTH {
        return Err(CoreError::storage("NBT nesting depth exceeded"));
    }
    let mut map = BTreeMap::new();
    loop {
        let tag = read_u8(r)?;
        if tag == 0 {
            break;
        }
        let name = read_string(r)?;
        let val = read_payload(r, tag, depth + 1)?;
        map.insert(name, val);
    }
    Ok(map)
}

fn read_payload<R: Read>(r: &mut R, tag: u8, depth: usize) -> CoreResult<NbtValue> {
    if depth > MAX_NBT_DEPTH {
        return Err(CoreError::storage("NBT nesting depth exceeded"));
    }
    match tag {
        1 => Ok(NbtValue::Byte(read_u8(r)? as i8)),
        2 => Ok(NbtValue::Short(read_i16(r)?)),
        3 => Ok(NbtValue::Int(read_i32(r)?)),
        4 => Ok(NbtValue::Long(read_i64(r)?)),
        5 => {
            let mut b = [0u8; 4];
            r.read_exact(&mut b)
                .map_err(|e| CoreError::storage(format!("unexpected EOF in NBT float: {e}")))?;
            Ok(NbtValue::Float(f32::from_be_bytes(b)))
        }
        6 => {
            let mut b = [0u8; 8];
            r.read_exact(&mut b)
                .map_err(|e| CoreError::storage(format!("unexpected EOF in NBT double: {e}")))?;
            Ok(NbtValue::Double(f64::from_be_bytes(b)))
        }
        7 => {
            let len = read_i32(r)?;
            if len < 0 || (len as usize) > MAX_COLLECTION_LEN {
                return Err(CoreError::storage("invalid NBT byte array length"));
            }
            let mut buf = vec![0u8; len as usize];
            r.read_exact(&mut buf)
                .map_err(|e| CoreError::storage(format!("unexpected EOF in NBT byte array: {e}")))?;
            Ok(NbtValue::ByteArray(buf))
        }
        8 => Ok(NbtValue::String(read_string(r)?)),
        9 => {
            let elem_tag = read_u8(r)?;
            let len = read_i32(r)?;
            if len < 0 || (len as usize) > MAX_COLLECTION_LEN {
                return Err(CoreError::storage("invalid NBT list length"));
            }
            let mut items = Vec::with_capacity((len as usize).min(256));
            for _ in 0..len {
                items.push(read_payload(r, elem_tag, depth + 1)?);
            }
            Ok(NbtValue::List(elem_tag, items))
        }
        10 => Ok(NbtValue::Compound(read_compound(r, depth + 1)?)),
        11 => {
            let len = read_i32(r)?;
            if len < 0 || (len as usize) > MAX_COLLECTION_LEN {
                return Err(CoreError::storage("invalid NBT int array length"));
            }
            let mut items = Vec::with_capacity((len as usize).min(256));
            for _ in 0..len {
                items.push(read_i32(r)?);
            }
            Ok(NbtValue::IntArray(items))
        }
        12 => {
            let len = read_i32(r)?;
            if len < 0 || (len as usize) > MAX_COLLECTION_LEN {
                return Err(CoreError::storage("invalid NBT long array length"));
            }
            let mut items = Vec::with_capacity((len as usize).min(256));
            for _ in 0..len {
                items.push(read_i64(r)?);
            }
            Ok(NbtValue::LongArray(items))
        }
        other => Err(CoreError::storage(format!("unknown NBT tag id: {other}"))),
    }
}

fn write_string<W: Write>(w: &mut W, s: &str) -> CoreResult<()> {
    let bytes = s.as_bytes();
    let len = u16::try_from(bytes.len())
        .map_err(|_| CoreError::validation(None, "NBT string exceeds 65535 bytes"))?;
    w.write_all(&len.to_be_bytes())?;
    w.write_all(bytes)?;
    Ok(())
}

fn write_compound<W: Write>(w: &mut W, map: &BTreeMap<String, NbtValue>) -> CoreResult<()> {
    for (k, v) in map {
        w.write_all(&[v.tag_id()])?;
        write_string(w, k)?;
        write_payload(w, v)?;
    }
    w.write_all(&[0u8])?; // TAG_End
    Ok(())
}

fn write_payload<W: Write>(w: &mut W, val: &NbtValue) -> CoreResult<()> {
    match val {
        NbtValue::Byte(v) => w.write_all(&[*v as u8])?,
        NbtValue::Short(v) => w.write_all(&v.to_be_bytes())?,
        NbtValue::Int(v) => w.write_all(&v.to_be_bytes())?,
        NbtValue::Long(v) => w.write_all(&v.to_be_bytes())?,
        NbtValue::Float(v) => w.write_all(&v.to_be_bytes())?,
        NbtValue::Double(v) => w.write_all(&v.to_be_bytes())?,
        NbtValue::ByteArray(bytes) => {
            let len = i32::try_from(bytes.len())
                .map_err(|_| CoreError::storage("NBT byte array too large"))?;
            w.write_all(&len.to_be_bytes())?;
            w.write_all(bytes)?;
        }
        NbtValue::String(s) => write_string(w, s)?,
        NbtValue::List(elem_tag, items) => {
            let tag = items.first().map(NbtValue::tag_id).unwrap_or(*elem_tag);
            w.write_all(&[tag])?;
            let len = i32::try_from(items.len())
                .map_err(|_| CoreError::storage("NBT list too large"))?;
            w.write_all(&len.to_be_bytes())?;
            for item in items {
                write_payload(w, item)?;
            }
        }
        NbtValue::Compound(map) => write_compound(w, map)?,
        NbtValue::IntArray(items) => {
            let len = i32::try_from(items.len())
                .map_err(|_| CoreError::storage("NBT int array too large"))?;
            w.write_all(&len.to_be_bytes())?;
            for v in items {
                w.write_all(&v.to_be_bytes())?;
            }
        }
        NbtValue::LongArray(items) => {
            let len = i32::try_from(items.len())
                .map_err(|_| CoreError::storage("NBT long array too large"))?;
            w.write_all(&len.to_be_bytes())?;
            for v in items {
                w.write_all(&v.to_be_bytes())?;
            }
        }
    }
    Ok(())
}
