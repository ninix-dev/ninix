//! HDIFF13 单文件差量。四段数据分别是覆盖区间、游程指令、差值和新增内容。
//! 独立读取 Zstandard 流，覆盖区间只从未修改的源文件读取。
use super::*;
use std::io::{BufReader, Read, Seek, SeekFrom};

fn byte(r: &mut impl Read) -> Result<u8> {
    let mut b = [0];
    r.read_exact(&mut b)?;
    Ok(b[0])
}
fn integer(r: &mut impl Read, bits: u8) -> Result<(u8, u64)> {
    let mut b = byte(r)?;
    let tag = if bits == 0 { 0 } else { b >> (8 - bits) };
    let mut more = 128u8 >> bits;
    let mut value = u64::from(b & (more - 1));
    while b & more != 0 {
        b = byte(r)?;
        more = 128;
        value = value.checked_mul(128).context("增量补丁长度异常")? + u64::from(b & 127);
    }
    Ok((tag, value))
}
fn int(r: &mut impl Read) -> Result<u64> {
    Ok(integer(r, 0)?.1)
}

type Stream<'a> = BufReader<Box<dyn Read + 'a>>;
fn stream<'a>(input: &mut &'a [u8], (size, packed): (u64, u64)) -> Result<Stream<'a>> {
    let len = if packed == 0 { size } else { packed };
    let (data, rest) = input.split_at_checked(len as usize).context("补丁截断")?;
    *input = rest;
    let reader: Box<dyn Read> = if packed == 0 {
        Box::new(data)
    } else {
        let mut decoder = zstd::Decoder::new(data)?;
        decoder.window_log_max(28)?;
        Box::new(decoder.take(size))
    };
    Ok(BufReader::new(reader))
}
struct Runs<'a> {
    ops: Stream<'a>,
    data: Stream<'a>,
    left: u64,
    fill: Option<u8>,
    scratch: Vec<u8>,
}
impl Runs<'_> {
    fn consume(&mut self, buf: &mut [u8], add: bool) -> Result<()> {
        let mut pos = 0;
        while pos < buf.len() {
            if self.left == 0 {
                let (op, len) = integer(&mut self.ops, 2)?;
                self.left = len.checked_add(1).context("游程长度无效")?;
                self.fill = match op {
                    0 => Some(0),
                    1 => Some(255),
                    2 => Some(byte(&mut self.data)?),
                    _ => None,
                };
            }
            let n = (self.left as usize).min(buf.len() - pos);
            let dest = &mut buf[pos..pos + n];
            if let Some(v) = self.fill {
                if add && v != 0 {
                    for b in dest {
                        *b = b.wrapping_add(v);
                    }
                }
            } else {
                self.data.read_exact(&mut self.scratch[..n])?;
                if add {
                    for (b, delta) in dest.iter_mut().zip(&self.scratch) {
                        *b = b.wrapping_add(*delta)
                    }
                }
            }
            pos += n;
            self.left -= n as u64;
        }
        Ok(())
    }
}

pub fn apply(
    mut input: &[u8],
    old: &mut (impl Read + Seek),
    old_size: u64,
    out: &mut impl Write,
    size: u64,
    run: &Run,
) -> Result<()> {
    let end = input
        .iter()
        .take(32)
        .position(|v| *v == 0)
        .context("未知补丁头")?;
    ensure!(
        matches!(&input[..end], b"HDIFF13&zstd" | b"HDIFF13&"),
        "未知差量压缩格式"
    );
    input = &input[end + 1..];
    ensure!(
        int(&mut input)? == size && int(&mut input)? == old_size,
        "增量版本不符"
    );
    let count = int(&mut input)?;
    let mut lengths = [(0, 0); 4];
    for pair in &mut lengths {
        *pair = (int(&mut input)?, int(&mut input)?)
    }
    let mut covers = stream(&mut input, lengths[0])?;
    let mut runs = Runs {
        ops: stream(&mut input, lengths[1])?,
        data: stream(&mut input, lengths[2])?,
        left: 0,
        fill: None,
        scratch: vec![0; 65536],
    };
    let mut literals = stream(&mut input, lengths[3])?;
    ensure!(
        input.is_empty() && count <= size.saturating_add(1),
        "补丁数据异常"
    );
    let mut buf = vec![0; 65536];
    let mut copy = |from: &mut dyn Read, mut n: u64, add: bool| -> Result<()> {
        while n > 0 {
            run.check()?;
            let slice = &mut buf[..n.min(65536) as usize];
            from.read_exact(slice)?;
            runs.consume(slice, add)?;
            out.write_all(slice)?;
            n -= slice.len() as u64;
        }
        Ok(())
    };
    let (mut last, mut pos) = (0u64, 0u64);
    for _ in 0..count {
        let (sign, delta) = integer(&mut covers, 1)?;
        let offset = if sign == 0 {
            last.checked_add(delta)
        } else {
            last.checked_sub(delta)
        }
        .context("补丁位置无效")?;
        let gap = int(&mut covers)?;
        let len = int(&mut covers)?;
        ensure!(
            gap <= size - pos
                && len <= size - pos - gap
                && offset <= old_size
                && len <= old_size - offset,
            "补丁区间越界"
        );
        copy(&mut literals, gap, false)?;
        old.seek(SeekFrom::Start(offset))?;
        copy(old, len, true)?;
        pos += gap + len;
        last = offset + len;
    }
    copy(&mut literals, size - pos, false)?;
    Ok(())
}
