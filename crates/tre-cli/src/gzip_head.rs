use std::cell::RefCell;

use libdeflater::{crc32, CompressionLvl, Compressor, Crc};
use miniz_oxide::deflate::core::{
    compress_to_output, create_comp_flags_from_zip_params, CompressorOxide, TDEFLFlush, TDEFLStatus,
};

const MIN_HEAD_BYTES: usize = 1024;
const MAX_HTML_BYTES: usize = 16 * 1024;
const GZIP_HEADER: [u8; 10] = [0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255];

pub(super) struct PreparedHead {
    len: usize,
    crc: u32,
    blocks: Vec<u8>,
}

thread_local! {
    static TAIL_GZIP: RefCell<Compressor> =
        RefCell::new(Compressor::new(CompressionLvl::new(1).expect("level one is supported")));
}

/// The head belongs to the immutable template and contains no request data.
pub(super) fn prepare(head: &str) -> Option<PreparedHead> {
    if !(MIN_HEAD_BYTES..MAX_HTML_BYTES).contains(&head.len()) {
        return None;
    }
    let flags = create_comp_flags_from_zip_params(6, -15, 0);
    let mut compressor = CompressorOxide::new(flags);
    let mut blocks = GZIP_HEADER.to_vec();
    // Sync flush completes the prefix with a byte-aligned, non-final
    // stored block. The tail starts at that boundary with a new dictionary.
    let (status, used) = compress_to_output(&mut compressor, head.as_bytes(), TDEFLFlush::Sync, |bytes| {
        blocks.extend_from_slice(bytes);
        true
    });
    if status != TDEFLStatus::Okay || used != head.len() ||
        !blocks.ends_with(&[0, 0, 255, 255]) || blocks.len() >= head.len()
    {
        return None;
    }
    Some(PreparedHead { len: head.len(), crc: crc32(head.as_bytes()), blocks })
}

/// Complete a single gzip member using the freshly rendered tail.
pub(super) fn encode(head: &PreparedHead, html: &[u8]) -> Option<Vec<u8>> {
    if !(1400..=MAX_HTML_BYTES).contains(&html.len()) {
        return None;
    }
    let tail = html.get(head.len..)?;
    TAIL_GZIP.with(|compressor| {
        let mut compressor = compressor.borrow_mut();
        let bound = head.blocks.len() + compressor.deflate_compress_bound(tail.len());
        let mut body = Vec::with_capacity(bound + 8);
        body.extend_from_slice(&head.blocks);
        body.resize(bound, 0);
        let compressed = compressor.deflate_compress(tail, &mut body[head.blocks.len()..]).ok()?;
        let size = head.blocks.len() + compressed;
        if size + 8 >= html.len() {
            return None;
        }
        body.truncate(size);
        let mut crc = Crc::with_initial(head.crc);
        crc.update(tail);
        body.extend_from_slice(&crc.sum().to_le_bytes());
        body.extend_from_slice(&(html.len() as u32).to_le_bytes());
        Some(body)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuses_only_the_head_across_distinct_dynamic_responses() {
        let head = "<style>p{display:block}</style>".repeat(80);
        let prepared = prepare(&head).unwrap();
        let mut decoder = libdeflater::Decompressor::new();
        for value in ["first", "Cây tre 🌿"] {
            let tail = format!("<main>{value}</main></body></html>");
            let html = format!("{head}{tail}");
            let bytes = encode(&prepared, html.as_bytes()).unwrap();
            assert_eq!(&bytes[..prepared.blocks.len()], prepared.blocks);
            let mut output = vec![0; html.len()];
            assert_eq!(decoder.gzip_decompress(&bytes, &mut output).unwrap(), html.len());
            assert_eq!(output, html.as_bytes());
        }
        assert!(prepare("short").is_none());
        assert!(encode(&prepared, &[0; MAX_HTML_BYTES + 1]).is_none());
    }
}
