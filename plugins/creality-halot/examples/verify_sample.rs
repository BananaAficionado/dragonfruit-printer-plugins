//! Reads a Halot Sky `.cxdlp`, writes it again, and compares the two byte for byte.
//!
//! cargo run --release --example verify_sample -- known-good.cxdlp

use creality_halot::cxdlp::{Reader, Writer};

fn main() {
    let path = std::env::args().nth(1).expect("usage: verify_sample <file.cxdlp>");
    let mut r = Reader::open(path.as_ref()).expect("read");
    println!("{} layers, {:?}", r.layers, r.header);
    let mut w = Writer::new(r.header.clone(), r.thumbnails.clone()).expect("writer");
    let start = std::time::Instant::now();
    for i in 0..r.layers {
        let img = r.next_layer().expect("layer");
        w.layer(i, img.chunk_by(|a, b| a == b).map(|c| (c.len(), c[0]))).expect("encode");
    }
    let mut out = Vec::new();
    w.finish(&mut out).expect("finish");
    let original = std::fs::read(&path).unwrap();
    let first = original.iter().zip(&out).position(|(a, b)| a != b);
    println!("original {} bytes, ours {} bytes, first difference {first:?}, {:?}", original.len(), out.len(), start.elapsed());
    std::process::exit((original != out) as i32);
}
