use crate::Document;
use std::fmt;

/// Ошибка парсинга данных в документ.
#[derive(Debug, Clone)]
pub enum ParseError {
    /// Формат не распознан (ни один из зарегистрированных `CadFormat` не подошёл).
    UnsupportedFormat,
    /// Данные не соответствуют формату (синтаксис, структура).
    InvalidData(String),
    /// Ошибка ввода-вывода (например, при чтении файла).
    Io(String),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedFormat => write!(f, "unsupported format"),
            Self::InvalidData(m) => write!(f, "invalid data: {m}"),
            Self::Io(m) => write!(f, "io error: {m}"),
        }
    }
}

impl std::error::Error for ParseError {}

/// Ошибка сериализации документа в формат.
#[derive(Debug, Clone)]
pub enum SerializeError {
    /// Формат не поддерживает запись (`supports_write() == false`).
    NotSupported,
    /// Ошибка сериализации.
    Serialization(String),
}

impl fmt::Display for SerializeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotSupported => write!(f, "format does not support writing"),
            Self::Serialization(m) => write!(f, "serialization error: {m}"),
        }
    }
}

impl std::error::Error for SerializeError {}

pub trait CadFormat: Send + Sync {
    /// Уникальный идентификатор формата (например, "aicad-json", "dxf", "dwg").
    fn format_id(&self) -> &'static str;

    /// Человекочитаемое имя (для логов/UI).
    fn format_name(&self) -> &'static str {
        self.format_id()
    }

    /// Проверяет, может ли формат прочитать данные (по сигнатуре/расширению).
    fn can_parse(&self, data: &[u8]) -> bool;

    /// Парсит сырые данные в граф.
    fn parse(&self, data: &[u8]) -> Result<Document, ParseError>;

    /// Поддерживает ли формат запись.
    fn supports_write(&self) -> bool {
        true
    }

    /// Сериализует граф обратно в формат.
    fn serialize(&self, doc: &Document) -> Result<Vec<u8>, SerializeError>;
}
