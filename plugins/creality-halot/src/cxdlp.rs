//! The Halot Sky's `.cxdlp` file (`CXSW3DV2`, version 2).
//!
//! Worked out from a file that a Halot Sky printed; see "Halot Sky file format" in the
//! repository's NOTES.md. This is not the `.cxdlpv4` layout newer Halots use.
//! All numbers are big-endian. The settings are whole numbers.

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

use base64::Engine;
use dragonfruit_plugin_sdk::{EncodeStart, Encoder, LayerRef, Runs, SlotKind};
use serde_json::Value;

pub const MAGIC: &[u8] = b"CXSW3DV2\0";
/// Name the Halot Sky uses for itself inside its files.
const PRINTER: &[u8] = b"CL-89\0";
pub const THUMBNAILS: [usize; 3] = [116, 290, 290];
/// The coordinate packing holds 13 bits of y and 14 bits of x.
const MAX_HEIGHT: usize = 1 << 13;
const MAX_WIDTH: usize = 1 << 14;
const FULL_LIGHT: u16 = 255;

/// Lift, retract and light power apply to every layer: in the file this was worked out
/// from, the bottom and normal values are equal, so which is which is not proven.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub exposure_s: u16,
    pub wait_before_cure_s: u16,
    pub bottom_exposure_s: u16,
    pub bottom_layers: u16,
    pub lift_mm: u16,
    pub lift_mm_s: u16,
    pub retract_mm_s: u16,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Header {
    pub width: usize,
    pub height: usize,
    pub bed_mm: [f64; 2],
    pub layer_height_mm: f64,
    pub settings: Settings,
}

/// A vertical run of equal pixels: rows `y0..=y1` of column `x`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line {
    pub y0: u16,
    pub y1: u16,
    pub x: u16,
    pub gray: u8,
}

impl Line {
    fn pack(self) -> [u8; 6] {
        let v = (self.y0 as u64) << 27 | (self.y1 as u64) << 14 | self.x as u64;
        let b = v.to_be_bytes();
        [b[3], b[4], b[5], b[6], b[7], self.gray]
    }

    fn unpack(b: &[u8]) -> Self {
        let v = b[..5].iter().fold(0u64, |v, &b| v << 8 | b as u64);
        Self { y0: (v >> 27) as u16, y1: (v >> 14 & 0x1FFF) as u16, x: (v & 0x3FFF) as u16, gray: b[5] }
    }
}

/// Turns row-major runs into column lines, reusing its buffers between layers.
struct Rasteriser {
    width: usize,
    height: usize,
    mask: Vec<u8>,
    block: Vec<u8>,
}

impl Rasteriser {
    fn new(width: usize, height: usize) -> Self {
        Self { width, height, mask: vec![0; width * height], block: vec![0; BLOCK * height] }
    }

    fn lines(&mut self, runs: impl Iterator<Item = (usize, u8)>) -> Result<Vec<Line>, String> {
        let (w, h) = (self.width, self.height);
        self.mask.fill(0);
        let (mut pos, mut lit) = (0usize, None::<(usize, usize)>);
        for (len, gray) in runs {
            let end = pos + len;
            if end > self.mask.len() {
                return Err("layer has more pixels than the screen".into());
            }
            if gray != 0 && len > 0 {
                self.mask[pos..end].fill(gray);
                let rows = (pos / w, (end - 1) / w);
                lit = Some(lit.map_or(rows, |(a, _)| (a, rows.1)));
            }
            pos = end;
        }
        if pos != self.mask.len() {
            return Err(format!("layer has {pos} pixels, expected {}", self.mask.len()));
        }
        let Some((top, bottom)) = lit else { return Ok(Vec::new()) };

        let mut out = Vec::new();
        for x0 in (0..w).step_by(BLOCK) {
            let n = BLOCK.min(w - x0);
            // Transpose a strip of columns so each one can be read in order.
            let mut any = false;
            for y in top..=bottom {
                let row = &self.mask[y * w + x0..][..n];
                any |= row.iter().any(|&g| g != 0);
                for (i, &g) in row.iter().enumerate() {
                    self.block[i * h + y] = g;
                }
            }
            if !any {
                continue;
            }
            for i in 0..n {
                let col = &self.block[i * h..][..h];
                let mut y = top;
                while y <= bottom {
                    let gray = col[y];
                    let start = y;
                    while y <= bottom && col[y] == gray {
                        y += 1;
                    }
                    if gray != 0 {
                        out.push(Line { y0: start as u16, y1: (y - 1) as u16, x: (x0 + i) as u16, gray });
                    }
                }
            }
        }
        Ok(out)
    }
}
const BLOCK: usize = 64;

/// Pixels in the largest connected region (diagonals count), which the file stores per
/// layer. `lines` must be ordered by x, then y.
pub fn largest_area(lines: &[Line]) -> u32 {
    fn find(parent: &mut [u32], mut i: u32) -> u32 {
        while parent[i as usize] != i {
            parent[i as usize] = parent[parent[i as usize] as usize];
            i = parent[i as usize];
        }
        i
    }
    let mut parent: Vec<u32> = (0..lines.len() as u32).collect();
    let mut join = |a: usize, b: usize| {
        let (a, b) = (find(&mut parent, a as u32), find(&mut parent, b as u32));
        parent[a as usize] = b;
    };
    let mut prev = 0..0;
    let mut start = 0;
    while start < lines.len() {
        let x = lines[start].x;
        let end = start + lines[start..].iter().take_while(|l| l.x == x).count();
        for i in start + 1..end {
            if lines[i].y0 == lines[i - 1].y1 + 1 {
                join(i - 1, i);
            }
        }
        if !prev.is_empty() && lines[prev.start].x + 1 == x {
            let (mut i, mut j) = (prev.start, start);
            while i < prev.end && j < end {
                let (a, b) = (lines[i], lines[j]);
                if a.y0 <= b.y1 + 1 && b.y0 <= a.y1 + 1 {
                    join(i, j);
                }
                if a.y1 < b.y1 { i += 1 } else { j += 1 }
            }
        }
        prev = start..end;
        start = end;
    }
    let mut area = vec![0u32; lines.len()];
    for (i, l) in lines.iter().enumerate() {
        area[find(&mut parent, i as u32) as usize] += (l.y1 - l.y0 + 1) as u32;
    }
    area.into_iter().max().unwrap_or(0)
}

/// Passes bytes through while keeping the running XOR the checksum needs.
struct Xor<W> {
    inner: W,
    xor: u8,
    bytes: u64,
}

impl<W: Write> Write for Xor<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.xor = buf[..n].iter().fold(self.xor, |x, b| x ^ b);
        self.bytes += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// Writes one file. Layers go to a temporary file first, because the per-layer areas
/// are stored ahead of them.
pub struct Writer {
    header: Header,
    thumbnails: [Vec<u8>; 3],
    raster: Rasteriser,
    /// Packed layers in the order they arrived.
    spool: BufWriter<File>,
    spooled: u64,
    /// By layer number.
    layers: Vec<Option<Spooled>>,
}

/// Where a packed layer sits in the spool.
#[derive(Clone, Copy)]
struct Spooled {
    area: u32,
    offset: u64,
    bytes: u64,
}

impl Writer {
    /// `thumbnails` are square RGB565 images of the sizes in [`THUMBNAILS`].
    pub fn new(header: Header, thumbnails: [Vec<u8>; 3]) -> Result<Self, String> {
        let (w, h) = (header.width, header.height);
        if w == 0 || h == 0 || w > MAX_WIDTH || h > MAX_HEIGHT {
            return Err(format!("the Halot file format cannot hold a {w} x {h} screen"));
        }
        let spool = BufWriter::new(tempfile::tempfile().map_err(|e| format!("temporary file: {e}"))?);
        Ok(Self { raster: Rasteriser::new(w, h), header, thumbnails, spool, spooled: 0, layers: Vec::new() })
    }

    /// Adds a layer given as row-major `(length, gray)` runs covering the whole screen.
    ///
    /// Layers may come in any order: DragonFruit smooths them on several threads and sends
    /// each when it is ready, although its SDK guide says they arrive in order.
    pub fn layer(&mut self, index: usize, runs: impl Iterator<Item = (usize, u8)>) -> Result<(), String> {
        if index >= u16::MAX as usize {
            return Err("too many layers (the limit is 65535)".into());
        }
        if self.layers.len() <= index {
            self.layers.resize(index + 1, None);
        }
        if self.layers[index].is_some() {
            return Err(format!("layer {index} arrived twice"));
        }
        let lines = self.raster.lines(runs)?;
        let area = largest_area(&lines);
        let bytes = 8 + 6 * lines.len() as u64 + 2;
        self.layers[index] = Some(Spooled { area, offset: self.spooled, bytes });
        self.spooled += bytes;
        let mut write = || -> std::io::Result<()> {
            self.spool.write_all(&area.to_be_bytes())?;
            self.spool.write_all(&(lines.len() as u32).to_be_bytes())?;
            for line in &lines {
                self.spool.write_all(&line.pack())?;
            }
            self.spool.write_all(b"\r\n")
        };
        write().map_err(|e| format!("temporary file: {e}"))
    }

    pub fn finish(mut self, out: impl Write) -> Result<u64, String> {
        let stored = self
            .layers
            .iter()
            .enumerate()
            .map(|(i, l)| l.ok_or_else(|| format!("layer {i} is missing")))
            .collect::<Result<Vec<_>, _>>()?;
        let layers = u16::try_from(stored.len()).map_err(|_| "too many layers (the limit is 65535)")?;
        let mut w = Xor { inner: BufWriter::new(out), xor: 0, bytes: 0 };
        let mut write = || -> std::io::Result<()> {
            let h = &self.header;
            let s = &h.settings;
            write_sized(&mut w, MAGIC)?;
            w.write_all(&2u16.to_be_bytes())?;
            write_sized(&mut w, PRINTER)?;
            for v in [layers, h.width as u16, h.height as u16] {
                w.write_all(&v.to_be_bytes())?;
            }
            w.write_all(&[0; 64])?;
            for t in &self.thumbnails {
                w.write_all(t)?;
                w.write_all(b"\r\n")?;
            }
            for text in [
                format!("{:.2}", h.bed_mm[0]),
                format!("{:.2}", h.bed_mm[1]),
                format!("{:.3}", h.layer_height_mm),
            ] {
                let utf16: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
                write_sized(&mut w, &utf16)?;
            }
            for v in [
                s.exposure_s, s.wait_before_cure_s, s.bottom_exposure_s, s.bottom_layers,
                s.lift_mm, s.lift_mm_s, s.lift_mm, s.lift_mm_s, s.retract_mm_s,
                FULL_LIGHT, FULL_LIGHT,
            ] {
                w.write_all(&v.to_be_bytes())?;
            }
            for layer in &stored {
                w.write_all(&layer.area.to_be_bytes())?;
            }
            w.write_all(b"\r\n")?;
            self.spool.flush()?;
            let spool = self.spool.get_mut();
            let mut packed = Vec::new();
            for layer in &stored {
                spool.seek(SeekFrom::Start(layer.offset))?;
                packed.resize(layer.bytes as usize, 0);
                spool.read_exact(&mut packed)?;
                w.write_all(&packed)?;
            }
            write_sized(&mut w, MAGIC)?;
            // XOR of every byte so far, sign-extended to 32 bits.
            let checksum = w.xor as i8 as i32;
            w.write_all(&checksum.to_be_bytes())?;
            w.flush()
        };
        write().map_err(|e| format!("cannot write the file: {e}"))?;
        Ok(w.bytes)
    }
}

fn write_sized(w: &mut impl Write, bytes: &[u8]) -> std::io::Result<()> {
    w.write_all(&(bytes.len() as u32).to_be_bytes())?;
    w.write_all(bytes)
}

// --- reading ---------------------------------------------------------------------

/// Reads files back, for layer previews and tests.
pub struct Reader {
    file: BufReader<File>,
    pub header: Header,
    pub layers: usize,
    pub thumbnails: [Vec<u8>; 3],
}

impl Reader {
    pub fn open(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse(BufReader::new(file)).map_err(|e| format!("not a Halot Sky .cxdlp file: {e}"))
    }

    fn parse(mut f: BufReader<File>) -> std::io::Result<Self> {
        let bad = |m: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, m.to_string());
        if read_sized(&mut f)? != MAGIC || read_u16(&mut f)? != 2 {
            return Err(bad("unknown version"));
        }
        read_sized(&mut f)?;
        let (layers, width, height) = (read_u16(&mut f)?, read_u16(&mut f)?, read_u16(&mut f)?);
        if width == 0 || height == 0 || width as usize > MAX_WIDTH || height as usize > MAX_HEIGHT {
            return Err(bad("bad screen size"));
        }
        f.seek_relative(64)?;
        let mut thumbnails: [Vec<u8>; 3] = Default::default();
        for (t, n) in thumbnails.iter_mut().zip(THUMBNAILS) {
            *t = vec![0; n * n * 2];
            f.read_exact(t)?;
            f.seek_relative(2)?;
        }
        let mut number = || -> std::io::Result<f64> {
            let b = read_sized(&mut f)?;
            let text: String = b.chunks_exact(2).map(|c| c[1] as char).collect();
            text.trim_end_matches('\0').parse().map_err(|_| bad("bad number"))
        };
        let (bed_w, bed_d, layer_height_mm) = (number()?, number()?, number()?);
        let mut s = [0u16; 11];
        for v in &mut s {
            *v = read_u16(&mut f)?;
        }
        f.seek_relative(4 * layers as i64 + 2)?;
        Ok(Self {
            file: f,
            header: Header {
                width: width as usize,
                height: height as usize,
                bed_mm: [bed_w, bed_d],
                layer_height_mm,
                settings: Settings {
                    exposure_s: s[0], wait_before_cure_s: s[1], bottom_exposure_s: s[2], bottom_layers: s[3],
                    lift_mm: s[6], lift_mm_s: s[7], retract_mm_s: s[8],
                },
            },
            layers: layers as usize,
            thumbnails,
        })
    }

    pub fn skip_layer(&mut self) -> std::io::Result<()> {
        self.file.seek_relative(4)?;
        let n = read_u32(&mut self.file)?;
        self.file.seek_relative(n as i64 * 6 + 2)
    }

    /// The next layer as a row-major grayscale image.
    pub fn next_layer(&mut self) -> std::io::Result<Vec<u8>> {
        let (w, h) = (self.header.width, self.header.height);
        let mut img = vec![0u8; w * h];
        self.file.seek_relative(4)?;
        let mut b = [0u8; 6];
        for _ in 0..read_u32(&mut self.file)? {
            self.file.read_exact(&mut b)?;
            let l = Line::unpack(&b);
            if l.x as usize >= w || l.y1 as usize >= h {
                return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "line outside the screen"));
            }
            for y in l.y0..=l.y1 {
                img[y as usize * w + l.x as usize] = l.gray;
            }
        }
        self.file.seek_relative(2)?;
        Ok(img)
    }
}

fn read_u16(r: &mut impl Read) -> std::io::Result<u16> {
    let mut b = [0; 2];
    r.read_exact(&mut b)?;
    Ok(u16::from_be_bytes(b))
}

fn read_u32(r: &mut impl Read) -> std::io::Result<u32> {
    let mut b = [0; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_be_bytes(b))
}

fn read_sized(r: &mut impl Read) -> std::io::Result<Vec<u8>> {
    let n = read_u32(r)?;
    if n > 256 {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "text too long"));
    }
    let mut b = vec![0; n as usize];
    r.read_exact(&mut b)?;
    Ok(b)
}

/// One layer as a PNG, for DragonFruit's layer browser, which counts layers from 1.
pub fn preview_png(path: &Path, layer: u32) -> Result<Vec<u8>, String> {
    let mut r = Reader::open(path)?;
    if layer == 0 || layer as usize > r.layers {
        return Err(format!("the file has {} layers", r.layers));
    }
    for _ in 1..layer {
        r.skip_layer().map_err(|e| e.to_string())?;
    }
    let img = r.next_layer().map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, r.header.width as u32, r.header.height as u32);
    enc.set_color(png::ColorType::Grayscale);
    enc.set_compression(png::Compression::Fast);
    enc.write_header().and_then(|mut w| w.write_image_data(&img)).map_err(|e| e.to_string())?;
    Ok(out)
}

// --- thumbnails ------------------------------------------------------------------

/// Fits a PNG into an `n` x `n` RGB565 image on black. No picture gives a black one.
fn thumbnail(rgb: Option<&(usize, usize, Vec<u8>)>, n: usize) -> Vec<u8> {
    let mut out = vec![0u8; n * n * 2];
    let Some((w, h, px)) = rgb else { return out };
    let side = (*w).max(*h);
    let (tw, th) = ((w * n / side).max(1), (h * n / side).max(1));
    let (ox, oy) = ((n - tw) / 2, (n - th) / 2);
    for y in 0..th {
        let ys = y * h / th..((y + 1) * h / th).max(y * h / th + 1);
        for x in 0..tw {
            let xs = x * w / tw..((x + 1) * w / tw).max(x * w / tw + 1);
            let mut sum = [0usize; 3];
            for sy in ys.clone() {
                for sx in xs.clone() {
                    for (s, v) in sum.iter_mut().zip(&px[(sy * w + sx) * 3..]) {
                        *s += *v as usize;
                    }
                }
            }
            let count = ys.len() * xs.len();
            let [r, g, b] = sum.map(|s| (s / count) as u16);
            let v = (r >> 3) << 11 | (g >> 2) << 5 | b >> 3;
            out[((y + oy) * n + x + ox) * 2..][..2].copy_from_slice(&v.to_be_bytes());
        }
    }
    out
}

fn decode_png(bytes: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = dec.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    if w == 0 || h == 0 {
        return None;
    }
    let step = info.color_type.samples();
    let rgb = buf[..w * h * step]
        .chunks_exact(step)
        .flat_map(|p| {
            let a = if step % 2 == 0 { p[step - 1] as u16 } else { 255 };
            let c = if step < 3 { [p[0]; 3] } else { [p[0], p[1], p[2]] };
            c.map(|v| (v as u16 * a / 255) as u8)
        })
        .collect();
    Some((w, h, rgb))
}

// --- DragonFruit -----------------------------------------------------------------

fn whole_seconds(name: &str, v: f64) -> Result<u16, String> {
    if (v - v.round()).abs() > 1e-6 || !(0.0..=600.0).contains(&v) {
        return Err(format!(
            "{name} is {v} s, but the Halot Sky's files only hold whole seconds. Change it in the material settings."
        ));
    }
    Ok(v.round() as u16)
}

/// Settings from the slice job. Exposure must be exact. Lift height rounds up and speeds
/// round down (never below 1 mm/s), so rounding never makes a move shorter or faster.
pub fn settings_from(metadata: &Value) -> Result<Settings, String> {
    let get = |path: &str, default: Option<f64>| {
        metadata.pointer(path).and_then(Value::as_f64).or(default)
            .ok_or_else(|| format!("the slice job has no {path}"))
    };
    let speed = |v: f64| ((v / 60.0 + 1e-6).floor().clamp(1.0, 50.0)) as u16;
    let s = Settings {
        exposure_s: whole_seconds("Exposure", get("/material/normalExposureSec", None)?)?,
        bottom_exposure_s: whole_seconds("Bottom exposure", get("/material/bottomExposureSec", None)?)?,
        wait_before_cure_s: whole_seconds("Wait before cure", get("/halot/waitBeforeCureSec", Some(1.0))?)?,
        bottom_layers: get("/material/bottomLayerCount", None)?.round().clamp(0.0, 1000.0) as u16,
        lift_mm: (get("/material/liftDistanceMm", None)? - 1e-6).ceil().clamp(1.0, 50.0) as u16,
        lift_mm_s: speed(get("/material/liftSpeedMmMin", None)?),
        retract_mm_s: speed(get("/material/retractSpeedMmMin", None)?),
    };
    if s.exposure_s == 0 || s.bottom_exposure_s == 0 {
        return Err("Exposure must be at least 1 s. Change it in the material settings.".into());
    }
    Ok(s)
}

#[derive(Default)]
pub struct CxdlpEncoder {
    writer: Option<Writer>,
    expected: u32,
}

impl Encoder for CxdlpEncoder {
    fn begin(&mut self, start: EncodeStart<'_>) -> Result<(), String> {
        let job = start.job;
        let num = |k: &str| job.get(k).and_then(Value::as_f64).ok_or_else(|| format!("the slice job has no {k}"));
        let metadata: Value = job
            .get("metadata_json")
            .and_then(Value::as_str)
            .and_then(|s| serde_json::from_str(s).ok())
            .ok_or("the slice job has no material settings")?;
        let picture = job
            .get("export_thumbnail_png_base64")
            .and_then(Value::as_str)
            .map(|s| s.rsplit(',').next().unwrap_or(s))
            .and_then(|s| base64::engine::general_purpose::STANDARD.decode(s).ok())
            .and_then(|b| decode_png(&b));
        let header = Header {
            width: num("source_width_px")? as usize,
            height: num("source_height_px")? as usize,
            bed_mm: [num("build_width_mm")?, num("build_depth_mm")?],
            layer_height_mm: num("layer_height_mm")?,
            settings: settings_from(&metadata)?,
        };
        if start.layers > u16::MAX as u32 {
            return Err("too many layers (the limit is 65535)".into());
        }
        self.expected = start.layers;
        self.writer = Some(Writer::new(header, THUMBNAILS.map(|n| thumbnail(picture.as_ref(), n)))?);
        Ok(())
    }

    fn layer(&mut self, layer: LayerRef<'_>) -> Result<(), String> {
        let w = self.writer.as_mut().ok_or("layer before begin")?;
        if layer.kind != SlotKind::Rle {
            return Err("expected run-length layers".into());
        }
        if layer.index >= self.expected {
            return Err(format!("layer {} of {}", layer.index, self.expected));
        }
        w.layer(layer.index as usize, Runs::new(layer.bytes)?.map(|r| (r.length as usize, r.value)))
    }

    fn finish(&mut self, output: &Path) -> Result<u64, String> {
        let w = self.writer.take().ok_or("finish before begin")?;
        let got = w.layers.iter().flatten().count();
        if got != self.expected as usize {
            return Err(format!("got {got} of {} layers", self.expected));
        }
        let file = File::create(output).map_err(|e| format!("{}: {e}", output.display()))?;
        w.finish(file)
    }

    fn cancel(&mut self) {
        self.writer = None;
    }
}
