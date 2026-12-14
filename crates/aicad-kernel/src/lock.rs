use async_trait::async_trait;
use std::fmt;
use std::time::Duration;

/// Кто держит блокировку. В реальной системе — user_id из токена.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockOwner(pub String);

#[derive(Debug)]
pub enum LockError {
    /// Документ уже заблокирован другим владельцем.
    AlreadyLocked {
        owner: LockOwner,
        expires_in: Duration,
    },
    /// Блокировка истекла (для renew/release).
    Expired,
    /// Владелец не совпадает.
    NotOwner { current: LockOwner },
    /// Внутренняя ошибка (БД, сеть).
    Backend(String),
}

impl fmt::Display for LockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AlreadyLocked { owner, expires_in } => write!(
                f,
                "document is locked by {} (expires in {:?})",
                owner.0, expires_in
            ),
            Self::Expired => write!(f, "lock expired"),
            Self::NotOwner { current } => {
                write!(f, "current lock owner is {}", current.0)
            }
            Self::Backend(m) => write!(f, "lock backend error: {m}"),
        }
    }
}

impl std::error::Error for LockError {}

/// Порт менеджера блокировок. TTL задаётся при захвате.
#[async_trait]
pub trait LockManager: Send + Sync {
    async fn acquire(
        &self,
        document_id: &str,
        owner: LockOwner,
        ttl: Duration,
    ) -> Result<(), LockError>;

    async fn renew(
        &self,
        document_id: &str,
        owner: LockOwner,
        ttl: Duration,
    ) -> Result<(), LockError>;

    async fn release(&self, document_id: &str, owner: LockOwner) -> Result<(), LockError>;

    async fn owner(&self, document_id: &str) -> Result<Option<LockOwner>, LockError>;

    // ============================================================
    // ЗАДЕЛ НА БУДУЩЕЕ: блокировка на уровне элемента.
    //
    // Сейчас трейт покрывает блокировку документа целиком.
    // Чтобы разрешить двум пользователям редактировать разные узлы
    // одной схемы, нужно добавить методы ниже и реализовать их в
    // InMemoryLockManager и PgLockManager.
    //
    // Kernel при этом не меняется: он просто вызывает
    // lock_manager.acquire_element(...) вместо acquire(...).
    //
    // async fn acquire_element(
    //     &self,
    //     document_id: &str,
    //     element_id: &str,
    //     owner: LockOwner,
    //     ttl: Duration,
    // ) -> Result<(), LockError>;
    //
    // async fn release_element(
    //     &self,
    //     document_id: &str,
    //     element_id: &str,
    //     owner: LockOwner,
    // ) -> Result<(), LockError>;
    //
    // async fn element_owner(
    //     &self,
    //     document_id: &str,
    //     element_id: &str,
    // ) -> Result<Option<LockOwner>, LockError>;
    // ============================================================
}
