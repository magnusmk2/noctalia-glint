//! Runs Auto's search on the benchmark scenes (bench/regions/dump_raw.py output) and
//! prints the share within IoU 0.9, to compare with the Python reference.
//!   cargo run --release --example autoparity -- bench/regions/raw-mv
#[path = "../src/color.rs"]
#[allow(dead_code)]
mod color;
#[path = "../src/auto.rs"]
#[allow(dead_code)]
mod auto;

fn iou(a: [usize; 4], b: [usize; 4]) -> f32 {
    let ix = a[2].min(b[2]).saturating_sub(a[0].max(b[0])) as f32;
    let iy = a[3].min(b[3]).saturating_sub(a[1].max(b[1])) as f32;
    let area = |r: [usize; 4]| ((r[2] - r[0]) * (r[3] - r[1])) as f32;
    ix * iy / (area(a) + area(b) - ix * iy)
}

fn main() {
    let dir = std::env::args().nth(1).expect("raw dir");
    let (mut n, mut hit, mut sum, mut ms) = (0, 0, 0f32, Vec::new());
    for line in std::fs::read_to_string(format!("{dir}/index.tsv")).unwrap().lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let (w, h): (usize, usize) = (f[2].parse().unwrap(), f[3].parse().unwrap());
        let truth: Vec<usize> = f[4..8].iter().map(|v| v.parse().unwrap()).collect();
        let bytes = std::fs::read(format!("{dir}/{}.rgb", f[0])).unwrap();
        let rgb: Vec<[u8; 3]> = bytes.as_chunks::<3>().0.to_vec();
        let mask: Vec<bool> = std::fs::read(format!("{dir}/{}.mask", f[0])).unwrap().iter().map(|&b| b != 0).collect();
        let t = std::time::Instant::now();
        let found = auto::find_in(&rgb, w, h, &mask);
        ms.push(t.elapsed().as_secs_f32() * 1000.0);
        let v = found.map_or(0.0, |b| iou(b, [truth[0], truth[1], truth[2], truth[3]]));
        if v < 0.9 { println!("{} {} found {:?} truth {:?} iou {:.2}", f[0], f[1], found, truth, v); }
        n += 1;
        hit += (v >= 0.9) as u32;
        sum += v;
    }
    ms.sort_by(f32::total_cmp);
    println!("{n} scenes: IoU>=0.9 {:.2}  mean IoU {:.3}  search p50 {:.1} ms", hit as f32 / n as f32, sum / n as f32, ms[ms.len() / 2]);
}
