use aicad_protocol::format::{CadFormat, ParseError, SerializeError};
use aicad_protocol::Document;
use acadrust::{DwgReader, DwgWriter};
use std::io::Write;

pub struct DwgFormat;

impl CadFormat for DwgFormat {
    fn format_id(&self) -> &'static str {
        "dwg"
    }

    fn format_name(&self) -> &'static str {
        "DWG (AutoCAD)"
    }

    fn can_parse(&self, data: &[u8]) -> bool {
        // DWG-сигнатуры: AC1009, AC1012, ..., AC1032
        data.len() >= 6
            && data.starts_with(b"AC10")
            && matches!(data[4], b'0'..=b'3')
    }

    fn parse(&self, data: &[u8]) -> Result<Document, ParseError> {
        // DwgReader требует файл (или Read+Seek), поэтому пишем во временный.
        let mut tmp = tempfile::NamedTempFile::new()
            .map_err(|e| ParseError::Io(e.to_string()))?;
        tmp.write_all(data)
            .map_err(|e| ParseError::Io(e.to_string()))?;
        tmp.flush()
            .map_err(|e| ParseError::Io(e.to_string()))?;

        let mut reader = DwgReader::from_file(tmp.path())
            .map_err(|e| ParseError::InvalidData(e.to_string()))?;
        let cad = reader
            .read()
            .map_err(|e| ParseError::InvalidData(e.to_string()))?;

        Ok(crate::format::dxf::cad_to_document(&cad))
    }

    fn serialize(&self, doc: &Document) -> Result<Vec<u8>, SerializeError> {
        let cad = crate::format::dxf::document_to_cad(doc)?;
        let tmp = tempfile::NamedTempFile::new()
            .map_err(|e| SerializeError::Serialization(e.to_string()))?;
        DwgWriter::write_to_file(tmp.path(), &cad)
            .map_err(|e| SerializeError::Serialization(e.to_string()))?;
        std::fs::read(tmp.path())
            .map_err(|e| SerializeError::Serialization(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use acadrust::CadDocument;
    use acadrust::entities::{Insert, Line};
    use acadrust::types::Vector3;

    fn minimal_dwg() -> Vec<u8> {
        let mut cad = CadDocument::new();
        // INSERT (блок) → Node
        let insert = Insert::new("pump", Vector3::new(0.0, 0.0, 0.0));
        //let insert = acadrust::entities::Insert::new("pump", acadrust::types::Vector3::new(0.0, 0.0, 0.0));
        cad.add_entity(acadrust::EntityType::Insert(insert)).unwrap();
        // LINE → Connection (между Insert)
        let line = Line::from_coords(0.0, 0.0, 0.0, 100.0, 0.0, 0.0);
        cad.add_entity(acadrust::EntityType::Line(line)).unwrap();
        // ... запись в Vec<u8> через DwgWriter...
        DwgWriter::write_to_vec(&cad).unwrap()
    }

    #[test]
    fn can_parse_dwg_signature() {
        let dwg = minimal_dwg();
        assert!(DwgFormat.can_parse(&dwg));
    }

    #[test]
    fn parse_minimal_dwg() {
        let dwg = minimal_dwg();
        let doc = DwgFormat.parse(&dwg).unwrap();
        assert!(!doc.nodes.is_empty());
    }
}