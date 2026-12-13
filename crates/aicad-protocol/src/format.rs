// crates/aicad-protocol/src/format.rs
pub trait CadFormat: Send + Sync {
    /// Уникальный идентификатор формата (например, "aicad-json-v1", "dxf", "dwg")
    fn format_id(&self) -> &'static str;

    /// Проверяет, может ли этот обработчик прочитать данный файл (по расширению или magic bytes)
    fn can_parse(&self, data: &[u8]) -> bool;

    /// Парсит сырые данные в абстрактное представление графа (используя aicad-graph)
    fn parse(&self, data: &[u8]) -> Result<GraphSnapshot, ParseError>;

    /// Сериализует граф обратно в формат (если поддержка записи есть)
    fn serialize(&self, snapshot: &GraphSnapshot) -> Result<Vec<u8>, SerializeError>;
}