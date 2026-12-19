use aicad_protocol::Document;
use aicad_protocol::format::{CadFormat, ParseError};

/// Реестр поддерживаемых форматов.
pub struct FormatRegistry {
    formats: Vec<Box<dyn CadFormat>>,
}

impl Default for FormatRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl FormatRegistry {
    pub fn new() -> Self {
        Self {
            formats: Vec::new(),
        }
    }

    /// Создаёт реестр с предустановленными форматами (AICAD JSON).
    pub fn with_defaults() -> Self {
        let mut reg = Self::new();
        reg.register(crate::format::json::AicadJsonFormat);
        reg.register(crate::format::dxf::DxfFormat);
        reg.register(crate::format::dwg::DwgFormat);
        reg
    }

    pub fn register(&mut self, format: impl CadFormat + 'static) {
        self.formats.push(Box::new(format));
    }

    /// Определяет формат по данным и парсит в `Document`.
    pub fn detect_and_parse(&self, data: &[u8]) -> Result<(Document, &'static str), ParseError> {
        for fmt in &self.formats {
            if fmt.can_parse(data) {
                let doc = fmt.parse(data)?;
                return Ok((doc, fmt.format_id()));
            }
        }
        Err(ParseError::UnsupportedFormat)
    }

    /// Находит формат по `format_id`.
    pub fn by_id(&self, format_id: &str) -> Option<&dyn CadFormat> {
        self.formats
            .iter()
            .find(|f| f.format_id() == format_id)
            .map(|f| f.as_ref())
    }

    /// Список всех зарегистрированных форматов.
    pub fn list(&self) -> Vec<&'static str> {
        self.formats.iter().map(|f| f.format_id()).collect()
    }
}
