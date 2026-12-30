use super::*;
use std::io::{Cursor, Read};
use zip::ZipArchive;
type Sections = Vec<(String, String)>;
const EXPANDED: u64 = 100 * 1024 * 1024;

pub(super) fn extract(
    file: &str,
    data: &[u8],
    args: &Map<String, Value>,
) -> Result<Value, McpError> {
    let sections = match file
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "pdf" => pdf_extract::extract_text_from_mem(data)
            .map_err(|_| McpError::Protocol)?
            .split('\x0c')
            .enumerate()
            .map(|(i, s)| (format!("Page {}", i + 1), s.into()))
            .collect(),
        "xlsx" => office(data, true)?,
        "docx" => office(data, false)?,
        _ => vec![(
            file.into(),
            std::str::from_utf8(data)
                .ok()
                .filter(|s| !s.contains('\0'))
                .ok_or(McpError::Protocol)?
                .into(),
        )],
    };
    let Some(index) = args.get("section").and_then(Value::as_u64) else {
        return Ok(
            json!({"file":file,"sections":sections.iter().enumerate().map(|(i,(name,s))|json!({"section":i,"title":name,"length":s.encode_utf16().count()})).collect::<Vec<_>>()}),
        );
    };
    let (title, text) = sections
        .get(index as usize)
        .ok_or(McpError::InvalidArguments)?;
    let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(12000) as usize;
    let mut pos = 0;
    let mut out = String::new();
    for c in text.chars() {
        if pos < offset && pos + c.len_utf16() > offset {
            return Err(McpError::InvalidArguments);
        }
        if pos >= offset && pos + c.len_utf16() > offset + limit {
            if out.is_empty() {
                return Err(McpError::InvalidArguments);
            }
            break;
        }
        if pos >= offset {
            out.push(c)
        }
        pos += c.len_utf16()
    }
    if offset > pos {
        return Err(McpError::InvalidArguments);
    }
    Ok(
        json!({"section":index,"title":title,"offset":offset,"text":out,"nextOffset":(pos<text.encode_utf16().count()).then_some(pos)}),
    )
}
fn xml(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    path: &str,
    remaining: &mut u64,
) -> Result<String, McpError> {
    let file = archive.by_name(path).map_err(|_| McpError::Protocol)?;
    let mut s = String::new();
    file.take(*remaining + 1)
        .read_to_string(&mut s)
        .map_err(|_| McpError::Protocol)?;
    *remaining = remaining
        .checked_sub(s.len() as u64)
        .ok_or(McpError::ResponseTooLarge)?;
    Ok(s)
}
fn text(node: roxmltree::Node<'_, '_>) -> String {
    node.descendants()
        .filter(|n| n.has_tag_name("t"))
        .filter_map(|n| n.text())
        .collect()
}
fn office(data: &[u8], xlsx: bool) -> Result<Sections, McpError> {
    let mut archive = ZipArchive::new(Cursor::new(data)).map_err(|_| McpError::Protocol)?;
    let mut remaining = EXPANDED;
    if !xlsx {
        let source = xml(&mut archive, "word/document.xml", &mut remaining)?;
        let doc = roxmltree::Document::parse(&source).map_err(|_| McpError::Protocol)?;
        let body = doc
            .descendants()
            .filter(|n| n.has_tag_name("p"))
            .map(text)
            .collect::<Vec<_>>()
            .join("\n");
        return Ok(vec![("Document".into(), body)]);
    }
    let mut shared = Vec::new();
    if archive.index_for_name("xl/sharedStrings.xml").is_some() {
        let source = xml(&mut archive, "xl/sharedStrings.xml", &mut remaining)?;
        let doc = roxmltree::Document::parse(&source).map_err(|_| McpError::Protocol)?;
        shared.extend(doc.descendants().filter(|n| n.has_tag_name("si")).map(text));
    }
    let mut paths: Vec<String> = archive
        .file_names()
        .filter(|p| p.starts_with("xl/worksheets/sheet") && p.ends_with(".xml"))
        .map(str::to_owned)
        .collect();
    paths.sort();
    let mut sections = vec![];
    let mut output = EXPANDED;
    for path in paths {
        let source = xml(&mut archive, &path, &mut remaining)?;
        let doc = roxmltree::Document::parse(&source).map_err(|_| McpError::Protocol)?;
        let mut body = String::new();
        for row in doc.descendants().filter(|n| n.has_tag_name("row")) {
            for (i, c) in row.children().filter(|n| n.has_tag_name("c")).enumerate() {
                let v = c
                    .children()
                    .find(|n| n.has_tag_name("v"))
                    .and_then(|n| n.text())
                    .unwrap_or("");
                let inline;
                let value = match c.attribute("t") {
                    Some("s") => v
                        .parse::<usize>()
                        .ok()
                        .and_then(|i| shared.get(i))
                        .ok_or(McpError::Protocol)?
                        .as_str(),
                    Some("inlineStr") => {
                        inline = text(c);
                        &inline
                    }
                    _ => v,
                };
                output = output
                    .checked_sub(value.len() as u64 + 1)
                    .ok_or(McpError::ResponseTooLarge)?;
                if i > 0 {
                    body.push('\t')
                }
                body.push_str(value);
            }
            body.push('\n');
        }
        sections.push((path, body));
    }
    if sections.is_empty() {
        return Err(McpError::Protocol);
    }
    Ok(sections)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn google_office_extracts_text_and_shared_strings() {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (path, s) in [
            (
                "word/document.xml",
                "<document><p><t>quote</t></p></document>",
            ),
            ("xl/sharedStrings.xml", "<sst><si><t>price</t></si></sst>"),
            (
                "xl/worksheets/sheet1.xml",
                r#"<sheet><row><c t="s"><v>0</v></c><c><v>42</v></c></row></sheet>"#,
            ),
        ] {
            zip.start_file(path, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(s.as_bytes()).unwrap();
        }
        let data = zip.finish().unwrap().into_inner();
        assert_eq!(office(&data, false).unwrap()[0].1, "quote");
        assert_eq!(office(&data, true).unwrap()[0].1, "price\t42\n");
    }
    #[test]
    fn csv_windows() {
        let args = json!({"section":0,"offset":2,"limit":2});
        let data = extract(
            "test.csv",
            "甲,乙\n42".as_bytes(),
            args.as_object().unwrap(),
        )
        .unwrap();
        assert_eq!(data["text"], "乙\n");
        assert_eq!(data["nextOffset"], 4)
    }
}
