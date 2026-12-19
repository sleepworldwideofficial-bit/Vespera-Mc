use anyhow::{bail, Context, Result};
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use std::io::{Cursor, Read, Write};
use std::path::Path;

/// 无损 NBT 数值节点（保留原始键顺序与字符串字节）
#[derive(Debug, Clone, PartialEq)]
pub enum NbtValue {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<u8>),
    String(Vec<u8>),
    List(u8, Vec<NbtValue>),
    Compound(Vec<(Vec<u8>, NbtValue)>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

/// NBT 根标签
#[derive(Debug, Clone, PartialEq)]
pub struct NbtRoot {
    pub name: Vec<u8>,
    pub value: NbtValue,
}

impl NbtValue {
    pub fn tag_id(&self) -> u8 {
        match self {
            NbtValue::Byte(_) => 1,
            NbtValue::Short(_) => 2,
            NbtValue::Int(_) => 3,
            NbtValue::Long(_) => 4,
            NbtValue::Float(_) => 5,
            NbtValue::Double(_) => 6,
            NbtValue::ByteArray(_) => 7,
            NbtValue::String(_) => 8,
            NbtValue::List(_, _) => 9,
            NbtValue::Compound(_) => 10,
            NbtValue::IntArray(_) => 11,
            NbtValue::LongArray(_) => 12,
        }
    }
}

impl NbtRoot {
    /// 获取 `Data` 复合标签只读引用（level.dat 主体节点）
    pub fn data_compound(&self) -> Option<&Vec<(Vec<u8>, NbtValue)>> {
        let NbtValue::Compound(root_fields) = &self.value else {
            return None;
        };
        for (k, v) in root_fields {
            if k == b"Data" {
                if let NbtValue::Compound(inner) = v {
                    return Some(inner);
                }
            }
        }
        None
    }

    /// 获取 `Data` 复合标签可变引用
    pub fn data_compound_mut(&mut self) -> Option<&mut Vec<(Vec<u8>, NbtValue)>> {
        let NbtValue::Compound(root_fields) = &mut self.value else {
            return None;
        };
        for (k, v) in root_fields {
            if k == b"Data" {
                if let NbtValue::Compound(inner) = v {
                    return Some(inner);
                }
            }
        }
        None
    }
}

pub fn compound_get<'a>(
    fields: &'a [(Vec<u8>, NbtValue)],
    key: &str,
) -> Option<&'a NbtValue> {
    let kb = key.as_bytes();
    fields.iter().find(|(k, _)| k.as_slice() == kb).map(|(_, v)| v)
}

pub fn compound_set(fields: &mut Vec<(Vec<u8>, NbtValue)>, key: &str, val: NbtValue) {
    let kb = key.as_bytes();
    if let Some((_, existing)) = fields.iter_mut().find(|(k, _)| k.as_slice() == kb) {
        *existing = val;
    } else {
        fields.push((kb.to_vec(), val));
    }
}

pub fn get_string(fields: &[(Vec<u8>, NbtValue)], key: &str) -> Option<String> {
    match compound_get(fields, key) {
        Some(NbtValue::String(bytes)) => Some(String::from_utf8_lossy(bytes).into_owned()),
        _ => None,
    }
}

pub fn set_string(fields: &mut Vec<(Vec<u8>, NbtValue)>, key: &str, val: &str) {
    compound_set(fields, key, NbtValue::String(val.as_bytes().to_vec()));
}

pub fn get_i32(fields: &[(Vec<u8>, NbtValue)], key: &str) -> Option<i32> {
    match compound_get(fields, key) {
        Some(NbtValue::Int(v)) => Some(*v),
        _ => None,
    }
}

pub fn set_i32(fields: &mut Vec<(Vec<u8>, NbtValue)>, key: &str, val: i32) {
    compound_set(fields, key, NbtValue::Int(val));
}

pub fn get_i8(fields: &[(Vec<u8>, NbtValue)], key: &str) -> Option<i8> {
    match compound_get(fields, key) {
        Some(NbtValue::Byte(v)) => Some(*v),
        _ => None,
    }
}

pub fn set_i8(fields: &mut Vec<(Vec<u8>, NbtValue)>, key: &str, val: i8) {
    compound_set(fields, key, NbtValue::Byte(val));
}

pub fn get_i64(fields: &[(Vec<u8>, NbtValue)], key: &str) -> Option<i64> {
    match compound_get(fields, key) {
        Some(NbtValue::Long(v)) => Some(*v),
        _ => None,
    }
}

pub fn set_i64(fields: &mut Vec<(Vec<u8>, NbtValue)>, key: &str, val: i64) {
    compound_set(fields, key, NbtValue::Long(val));
}

/// 从未压缩的 Big-Endian NBT 字节解析根标签
pub fn parse_nbt_bytes(bytes: &[u8]) -> Result<NbtRoot> {
    let mut cur = Cursor::new(bytes);
    let tag = read_u8(&mut cur)?;
    if tag == 0 {
        bail!("空 NBT 数据（根标签为 TAG_End）");
    }
    let name = read_string_bytes(&mut cur)?;
    let value = read_payload(&mut cur, tag)?;
    Ok(NbtRoot { name, value })
}

/// 将 NbtRoot 编码为 Big-Endian NBT 字节
pub fn encode_nbt_bytes(root: &NbtRoot) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    out.push(root.value.tag_id());
    write_string_bytes(&mut out, &root.name)?;
    write_payload(&mut out, &root.value)?;
    Ok(out)
}

/// 读取 Gzip 压缩的 NBT 文件（纯 Rust `flate2`，跨平台零外部依赖；非 gzip 头按未压缩解析）
pub fn read_gzip_nbt(path: &Path) -> Result<NbtRoot> {
    let raw = std::fs::read(path)
        .with_context(|| format!("读取 NBT 文件失败: {}", path.display()))?;
    let uncompressed = if raw.len() >= 2 && raw[0] == 0x1f && raw[1] == 0x8b {
        let mut decoder = GzDecoder::new(Cursor::new(&raw));
        let mut buf = Vec::new();
        decoder
            .read_to_end(&mut buf)
            .with_context(|| format!("Gzip 解压 NBT 失败: {}", path.display()))?;
        buf
    } else {
        raw
    };
    parse_nbt_bytes(&uncompressed)
}

/// 将 NbtRoot 以 Gzip 压缩格式原子写入磁盘（纯 Rust `flate2`）
pub fn write_gzip_nbt(path: &Path, root: &NbtRoot) -> Result<()> {
    let raw_nbt = encode_nbt_bytes(root)?;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&raw_nbt)?;
    let gz_bytes = encoder.finish()?;
    let tmp = path.with_extension("dat.tmp");
    std::fs::write(&tmp, &gz_bytes)?;
    if path.exists() {
        let _ = std::fs::remove_file(path);
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn read_u8(r: &mut Cursor<&[u8]>) -> Result<u8> {
    let mut b = [0u8; 1];
    r.read_exact(&mut b)?;
    Ok(b[0])
}

fn read_i8(r: &mut Cursor<&[u8]>) -> Result<i8> {
    Ok(read_u8(r)? as i8)
}

fn read_i16(r: &mut Cursor<&[u8]>) -> Result<i16> {
    let mut b = [0u8; 2];
    r.read_exact(&mut b)?;
    Ok(i16::from_be_bytes(b))
}

fn read_u16(r: &mut Cursor<&[u8]>) -> Result<u16> {
    let mut b = [0u8; 2];
    r.read_exact(&mut b)?;
    Ok(u16::from_be_bytes(b))
}

fn read_i32(r: &mut Cursor<&[u8]>) -> Result<i32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(i32::from_be_bytes(b))
}

fn read_i64(r: &mut Cursor<&[u8]>) -> Result<i64> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b)?;
    Ok(i64::from_be_bytes(b))
}

fn read_f32(r: &mut Cursor<&[u8]>) -> Result<f32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(f32::from_be_bytes(b))
}

fn read_f64(r: &mut Cursor<&[u8]>) -> Result<f64> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b)?;
    Ok(f64::from_be_bytes(b))
}

fn read_string_bytes(r: &mut Cursor<&[u8]>) -> Result<Vec<u8>> {
    let len = read_u16(r)? as usize;
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf)?;
    Ok(buf)
}

fn read_payload(r: &mut Cursor<&[u8]>, tag: u8) -> Result<NbtValue> {
    match tag {
        1 => Ok(NbtValue::Byte(read_i8(r)?)),
        2 => Ok(NbtValue::Short(read_i16(r)?)),
        3 => Ok(NbtValue::Int(read_i32(r)?)),
        4 => Ok(NbtValue::Long(read_i64(r)?)),
        5 => Ok(NbtValue::Float(read_f32(r)?)),
        6 => Ok(NbtValue::Double(read_f64(r)?)),
        7 => {
            let len = read_i32(r)?.max(0) as usize;
            let mut buf = vec![0u8; len];
            r.read_exact(&mut buf)?;
            Ok(NbtValue::ByteArray(buf))
        }
        8 => Ok(NbtValue::String(read_string_bytes(r)?)),
        9 => {
            let elem_tag = read_u8(r)?;
            let len = read_i32(r)?.max(0) as usize;
            let mut items = Vec::with_capacity(len.min(4096));
            for _ in 0..len {
                if elem_tag == 0 {
                    break;
                }
                items.push(read_payload(r, elem_tag)?);
            }
            Ok(NbtValue::List(elem_tag, items))
        }
        10 => {
            let mut fields = Vec::new();
            loop {
                let child_tag = read_u8(r)?;
                if child_tag == 0 {
                    break;
                }
                let child_name = read_string_bytes(r)?;
                let child_val = read_payload(r, child_tag)?;
                fields.push((child_name, child_val));
            }
            Ok(NbtValue::Compound(fields))
        }
        11 => {
            let len = read_i32(r)?.max(0) as usize;
            let mut items = Vec::with_capacity(len.min(4096));
            for _ in 0..len {
                items.push(read_i32(r)?);
            }
            Ok(NbtValue::IntArray(items))
        }
        12 => {
            let len = read_i32(r)?.max(0) as usize;
            let mut items = Vec::with_capacity(len.min(4096));
            for _ in 0..len {
                items.push(read_i64(r)?);
            }
            Ok(NbtValue::LongArray(items))
        }
        other => bail!("不支持的 NBT 标签类型: {other}"),
    }
}

fn write_string_bytes(out: &mut Vec<u8>, bytes: &[u8]) -> Result<()> {
    let len = u16::try_from(bytes.len()).context("NBT 字符串长度超过 u16 上限")?;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(bytes);
    Ok(())
}

fn write_payload(out: &mut Vec<u8>, val: &NbtValue) -> Result<()> {
    match val {
        NbtValue::Byte(v) => out.push(*v as u8),
        NbtValue::Short(v) => out.extend_from_slice(&v.to_be_bytes()),
        NbtValue::Int(v) => out.extend_from_slice(&v.to_be_bytes()),
        NbtValue::Long(v) => out.extend_from_slice(&v.to_be_bytes()),
        NbtValue::Float(v) => out.extend_from_slice(&v.to_be_bytes()),
        NbtValue::Double(v) => out.extend_from_slice(&v.to_be_bytes()),
        NbtValue::ByteArray(arr) => {
            out.extend_from_slice(&(arr.len() as i32).to_be_bytes());
            out.extend_from_slice(arr);
        }
        NbtValue::String(bytes) => write_string_bytes(out, bytes)?,
        NbtValue::List(elem_tag, items) => {
            out.push(*elem_tag);
            out.extend_from_slice(&(items.len() as i32).to_be_bytes());
            for item in items {
                write_payload(out, item)?;
            }
        }
        NbtValue::Compound(fields) => {
            for (k, v) in fields {
                out.push(v.tag_id());
                write_string_bytes(out, k)?;
                write_payload(out, v)?;
            }
            out.push(0); // TAG_End
        }
        NbtValue::IntArray(arr) => {
            out.extend_from_slice(&(arr.len() as i32).to_be_bytes());
            for v in arr {
                out.extend_from_slice(&v.to_be_bytes());
            }
        }
        NbtValue::LongArray(arr) => {
            out.extend_from_slice(&(arr.len() as i32).to_be_bytes());
            for v in arr {
                out.extend_from_slice(&v.to_be_bytes());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_nbt_roundtrip_and_gzip() {
        let root = NbtRoot {
            name: Vec::new(),
            value: NbtValue::Compound(vec![(
                b"Data".to_vec(),
                NbtValue::Compound(vec![
                    (b"LevelName".to_vec(), NbtValue::String(b"Vespera World".to_vec())),
                    (b"GameType".to_vec(), NbtValue::Int(0)),
                    (b"Difficulty".to_vec(), NbtValue::Byte(2)),
                    (b"allowCommands".to_vec(), NbtValue::Byte(1)),
                    (b"DayTime".to_vec(), NbtValue::Long(6000)),
                    (b"BorderSize".to_vec(), NbtValue::Double(59999968.0)),
                    (b"RandomArray".to_vec(), NbtValue::IntArray(vec![1, -2, 3])),
                ]),
            )]),
        };

        let raw = encode_nbt_bytes(&root).unwrap();
        let decoded = parse_nbt_bytes(&raw).unwrap();
        assert_eq!(root, decoded);

        // 验证 gzip 读写与修改保序
        let tmp_path = std::env::temp_dir().join(format!("vespera_nbt_{}.dat", std::process::id()));
        write_gzip_nbt(&tmp_path, &root).unwrap();
        let mut loaded = read_gzip_nbt(&tmp_path).unwrap();
        {
            let data = loaded.data_compound_mut().unwrap();
            set_string(data, "LevelName", "暮星新世界");
            set_i32(data, "GameType", 1);
        }
        write_gzip_nbt(&tmp_path, &loaded).unwrap();
        let reloaded = read_gzip_nbt(&tmp_path).unwrap();
        let data = reloaded.data_compound().unwrap();
        assert_eq!(get_string(data, "LevelName").as_deref(), Some("暮星新世界"));
        assert_eq!(get_i32(data, "GameType"), Some(1));
        assert_eq!(get_i8(data, "Difficulty"), Some(2));
        assert_eq!(get_i64(data, "DayTime"), Some(6000));

        let _ = std::fs::remove_file(&tmp_path);
    }
}
