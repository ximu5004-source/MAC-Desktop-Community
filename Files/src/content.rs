//! Bounded local readers for preview and content search. No plug-ins, macros,
//! link following, temporary extraction or external document processes.
use super::{Item, Kind};
use anyhow::{Context, Result, bail};
use std::{fs::File, io::Read};

const DOC_INPUT: u64 = 32 * 1024 * 1024;
const DOC_TEXT: usize = 16 * 1024 * 1024;
fn clip(mut text: String, length: usize) -> String {
    if text.len() > length {
        text.truncate(text.floor_char_boundary(length))
    }
    text
}
pub fn decode(bytes: &[u8]) -> Result<String> {
    if let Some(raw) = bytes.strip_prefix(&[0xff, 0xfe]) {
        return Ok(encoding_rs::UTF_16LE.decode(raw).0.into_owned());
    }
    if let Some(raw) = bytes.strip_prefix(&[0xfe, 0xff]) {
        return Ok(encoding_rs::UTF_16BE.decode(raw).0.into_owned());
    }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    if bytes.iter().take(8192).any(|b| *b == 0) {
        bail!("二进制文件")
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return Ok(s.to_owned());
    }
    if let Err(e) = std::str::from_utf8(bytes)
        && e.error_len().is_none()
        && e.valid_up_to() > 128
    {
        return Ok(String::from_utf8_lossy(&bytes[..e.valid_up_to()]).into_owned());
    }
    let (text, _, err) = encoding_rs::GB18030.decode(bytes);
    if err {
        bail!("未识别的文本编码")
    }
    Ok(text.into_owned())
}

fn xml_text(data: &[u8], text: &mut String, limit: usize) -> Result<()> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::Reader::from_reader(data);
    while text.len() < limit {
        match reader.read_event()? {
            Event::Eof => break,
            Event::Text(s) => text.push_str(&s.xml10_content()),
            Event::CData(s) => text.push_str(&s.xml10_content()),
            Event::GeneralRef(ref r) => {
                if let Some(ch) = r.resolve_char_ref()? {
                    text.push(ch)
                } else if let Some(s) = quick_xml::escape::resolve_predefined_entity(r.as_ref()) {
                    text.push_str(s)
                }
            }
            Event::End(t) => match t.local_name().as_ref() {
                "p" | "row" | "tr" | "si" | "table-row" => text.push('\n'),
                "c" | "tc" | "table-cell" => text.push('\t'),
                _ => {}
            },
            Event::Empty(t) => match t.local_name().as_ref() {
                "br" => text.push('\n'),
                "tab" => text.push('\t'),
                _ => {}
            },
            _ => {}
        }
    }
    Ok(())
}

fn office(input: File, limit: usize) -> Result<String> {
    let mut archive = zip::ZipArchive::new(input)?;
    if archive.len() > 30_000 {
        bail!("压缩目录过大")
    }
    let mut parts = archive
        .file_names()
        .filter(|n| {
            matches!(
                *n,
                "word/document.xml" | "xl/sharedStrings.xml" | "content.xml"
            ) || (n.starts_with("ppt/slides/slide")
                || n.starts_with("xl/worksheets/sheet")
                || n.starts_with("word/footer")
                || n.starts_with("word/header"))
                && n.ends_with(".xml")
        })
        .map(String::from)
        .collect::<Vec<_>>();
    parts.sort_by(|a, b| super::item::natural(a, b));
    let mut text = String::new();
    let mut budget = DOC_TEXT;
    for name in parts.into_iter().take(512) {
        if budget == 0 || text.len() >= limit {
            break;
        }
        let entry = archive.by_name(&name)?;
        if entry.size() > budget as u64 {
            continue;
        }
        let mut xml = Vec::new();
        entry.take(budget as u64 + 1).read_to_end(&mut xml)?;
        if xml.len() > budget {
            break;
        }
        budget -= xml.len();
        xml_text(&xml, &mut text, limit)?;
        text.push('\n');
    }
    Ok(clip(text, limit))
}

fn pdf(input: File, limit: usize) -> Result<String> {
    let mut bytes = Vec::new();
    input.take(DOC_INPUT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > DOC_INPUT {
        bail!("PDF 大于 32 MB")
    }
    let doc = lopdf::Document::load_mem_with_options(
        &bytes,
        lopdf::LoadOptions::with_max_decompressed_size(DOC_TEXT),
    )?;
    if doc.is_encrypted() {
        bail!("请在原应用中打开受保护的 PDF")
    }
    let mut out = String::new();
    for (page, _) in doc.get_pages().into_iter().take(256) {
        if let Ok(s) = doc.extract_text_with_limit(&[page], DOC_TEXT) {
            out.push_str(&s);
            out.push('\n')
        }
        if out.len() >= limit {
            break;
        }
    }
    Ok(clip(out, limit))
}
pub fn extract(item: &Item, limit: usize) -> Result<String> {
    if item.online_only() || item.link() || item.is_folder() {
        bail!("此项目不读取本地内容")
    }
    let limit = limit.min(DOC_TEXT);
    let suffix = item.extension.as_str();
    let office_file = matches!(
        suffix,
        "docx" | "pptx" | "xlsx" | "docm" | "xlsm" | "pptm" | "ods" | "odt" | "odp"
    );
    let document = office_file || suffix == "pdf";
    if document && item.size > DOC_INPUT {
        bail!("文档超过 32 MB，已跳过内容解析")
    }
    if !document
        && !matches!(item.kind, Kind::Document | Kind::Code | Kind::Other)
        && suffix != "svg"
    {
        bail!("此类型未提供文本预览")
    }
    if matches!(
        suffix,
        "doc"
            | "xls"
            | "ppt"
            | "et"
            | "dps"
            | "wps"
            | "pages"
            | "epub"
            | "dll"
            | "sys"
            | "dat"
            | "bin"
            | "db"
    ) {
        bail!("请用关联应用打开文件")
    }
    let f = File::open(&item.path).context("无法读取文件")?;
    if office_file {
        return office(f, limit);
    }
    if suffix == "pdf" {
        return pdf(f, limit);
    }
    let mut data = Vec::new();
    f.take(limit as u64).read_to_end(&mut data)?;
    Ok(clip(decode(&data)?, limit))
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn utf8_bom_utf16_and_local_text() {
        assert_eq!(decode(b"\xef\xbb\xbfhello").unwrap(), "hello");
        assert_eq!(decode(&[255, 254, 0x2d, 0x4e]).unwrap(), "中");
        assert_eq!(decode(&[214, 208, 206, 196]).unwrap(), "中文");
        assert!(decode(&[0, 0, 0, 1]).is_err());
        assert_eq!(clip("你好".into(), 5), "你");
    }
    #[test]
    fn docx_is_read_without_unpacking_images_or_running_actions() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("样稿.docx");
        let mut archive = zip::ZipWriter::new(File::create(&path).unwrap());
        for (name, xml) in [
            ("word/document.xml", "<w:p><w:t>报价 &amp; 预算</w:t></w:p>"),
            ("other.xml", "<c>excluded</c>"),
        ] {
            archive
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            archive.write_all(xml.as_bytes()).unwrap();
        }
        archive.finish().unwrap();
        let entry = Item::from_path(path).unwrap();
        assert_eq!(extract(&entry, 2000).unwrap().trim(), "报价 & 预算");
        assert!(
            crate::Query::parse("content:\"报价 & 预算\"")
                .unwrap()
                .hit(&entry)
                .is_some()
        );
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 1);
    }
}
