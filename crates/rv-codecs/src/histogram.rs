use rayon::prelude::*;
use rv_domain::HistogramData;

pub fn compute_histogram_rgba(rgba: &[u8]) -> HistogramData {
    if rgba.len() < 1024 * 1024 {
        return histogram_chunk(rgba);
    }
    rgba.par_chunks(512 * 1024)
        .map(histogram_chunk)
        .reduce(HistogramData::default, |mut a, b| {
            for i in 0..256 {
                a.red[i] += b.red[i];
                a.green[i] += b.green[i];
                a.blue[i] += b.blue[i];
                a.luma[i] += b.luma[i];
            }
            a.total_pixels += b.total_pixels;
            a
        })
}

fn histogram_chunk(rgba: &[u8]) -> HistogramData {
    let mut hist = HistogramData::default();
    for px in rgba.as_chunks::<4>().0 {
        let r = px[0];
        let g = px[1];
        let b = px[2];
        hist.red[r as usize] += 1;
        hist.green[g as usize] += 1;
        hist.blue[b as usize] += 1;
        let luma = (0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32)
            .round()
            .clamp(0.0, 255.0) as usize;
        hist.luma[luma] += 1;
        hist.total_pixels += 1;
    }
    hist
}
