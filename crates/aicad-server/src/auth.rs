use actix_web::{HttpResponse, Responder, web};
use aicad_kernel::lock::LockOwner;
use jsonwebtoken::{DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Serialize, Deserialize)]
pub struct Claims {
    pub sub: String, // user id (alice, bob)
    pub exp: usize,  // expiration (unix timestamp)
}

fn secret() -> String {
    std::env::var("JWT_SECRET").unwrap_or_else(|_| "dev-secret-change-me".into())
}

pub fn issue_token(user: &str) -> Result<String, jsonwebtoken::errors::Error> {
    let exp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as usize
        + 3600; // 1 hour
    let claims = Claims {
        sub: user.to_string(),
        exp,
    };
    encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(secret().as_bytes()),
    )
}

pub fn verify_token(token: &str) -> Result<Claims, jsonwebtoken::errors::Error> {
    let data = decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret().as_bytes()),
        &Validation::default(),
    )?;
    Ok(data.claims)
}

/// Извлекает владельца из `Authorization: Bearer <token>`.
/// Если токена нет/невалиден — возвращает `None`.
pub fn extract_owner(req: &actix_web::HttpRequest) -> Option<LockOwner> {
    let header = req.headers().get("authorization")?.to_str().ok()?;
    let token = header.strip_prefix("Bearer ")?;
    let claims = verify_token(token).ok()?;
    Some(LockOwner(claims.sub))
}

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub user: String,
}

#[derive(Debug, Serialize)]
pub struct LoginResponse {
    pub token: String,
    pub user: String,
}

/// `POST /api/auth/login` — выдаёт JWT для пользователя (для демо).
pub async fn login(body: web::Json<LoginRequest>) -> actix_web::Result<impl Responder> {
    let token = issue_token(&body.user)
        .map_err(|e| actix_web::error::ErrorInternalServerError(e.to_string()))?;
    Ok(HttpResponse::Ok().json(LoginResponse {
        token,
        user: body.user.clone(),
    }))
}
