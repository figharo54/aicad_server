use aicad_protocol::Document;
use aicad_protocol::format::{CadFormat, ParseError, SerializeError};

/// Формат «родного» JSON AICAD (ЕСКД / ГОСТ Э3).
pub struct AicadJsonFormat;

impl CadFormat for AicadJsonFormat {
    fn format_id(&self) -> &'static str {
        "aicad-json"
    }

    fn format_name(&self) -> &'static str {
        "AICAD JSON"
    }

    fn can_parse(&self, data: &[u8]) -> bool {
        serde_json::from_slice::<Document>(data).is_ok()
    }

    fn parse(&self, data: &[u8]) -> Result<Document, ParseError> {
        serde_json::from_slice(data).map_err(|e| ParseError::InvalidData(e.to_string()))
    }

    fn serialize(&self, doc: &Document) -> Result<Vec<u8>, SerializeError> {
        serde_json::to_vec_pretty(doc).map_err(|e| SerializeError::Serialization(e.to_string()))
    }
}
