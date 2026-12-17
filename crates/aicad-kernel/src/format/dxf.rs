// crates/aicad-kernel/src/format/dxf.rs
use acadrust::{DxfReader, DxfWriter};

pub struct DxfFormat;

impl CadFormat for DxfFormat {
    fn format_id(&self) -> &'static str { "dxf" }

    fn can_parse(&self, data: &[u8]) -> bool {
        // Проверка по сигнатуре или расширению
        data.starts_with(b"  0\r\nSECTION") || data.starts_with(b"  0\nSECTION")
    }

    fn parse(&self, data: &[u8]) -> Result<Document, FormatError> {
        let reader = DxfReader::from_reader(Cursor::new(data))?;
        let cad_doc = reader.read()?;
        // Маппинг cad_doc → ваш Document (узлы, соединения)
        // ...
    }

    fn serialize(&self, doc: &Document) -> Result<Vec<u8>, FormatError> {
        // Обратный маппинг Document → cad_doc
        let mut cad_doc = CadDocument::new();
        // ...
        let mut buf = Vec::new();
        DxfWriter::new(&cad_doc).write(&mut buf)?;
        Ok(buf)
    }
}