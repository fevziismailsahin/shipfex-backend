use axum::{
    routing::{get, post, delete, patch},
    Router,
    Json,
    extract::{State, Path, FromRequestParts},
    http::{Method, StatusCode, request::Parts},
    response::IntoResponse,
};
use bcrypt::{hash, verify};
use jsonwebtoken::{DecodingKey, EncodingKey, Header, Validation};
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{postgres::PgPoolOptions, PgPool, FromRow, migrate, Row};
use std::{net::SocketAddr, sync::Arc};
use time::{Duration, OffsetDateTime};
use tower_http::cors::{Any, CorsLayer};
use uuid::Uuid;

// --- Sabitler ---
static DEFAULT_TENANT_ID: Lazy<Uuid> = Lazy::new(|| {
    Uuid::parse_str("00000000-0000-0000-0000-000000000001")
        .expect("Geçersiz DEFAULT TENANT ID")
});

// --- Uygulama Durumu ---
#[derive(Clone)]
struct AppState {
    db: PgPool,
    jwt_secret: Arc<String>,
    access_token_minutes: i64,
    refresh_token_days: i64,
}

// --- Veri Modelleri ---

// Kullanıcı (DB modeli)
#[derive(Serialize, Deserialize, FromRow, Debug, Clone)]
struct User {
    id: Uuid,
    tenant_id: Uuid,
    email: String,
    password_hash: String,
    role: String,
    warehouse_id: Option<Uuid>,
    merchant_id: Option<Uuid>,
    created_at: OffsetDateTime,
}

// Kullanıcı (Response modeli)
#[derive(Serialize, Debug, Clone)]
struct PublicUser {
    id: Uuid,
    tenant_id: Uuid,
    email: String,
    role: String,
    warehouse_id: Option<Uuid>,
    merchant_id: Option<Uuid>,
}

// Ürün
#[derive(Serialize, Deserialize, FromRow)]
struct Product {
    id: i32,
    name: String,
    sku: String,
    stock: i32,
}

// Sipariş
#[derive(Serialize, Deserialize, FromRow)]
struct Order {
    id: i32,
    product_id: i32,
    customer: String,
    quantity: i32,
    status: String,
}

#[derive(Serialize, Deserialize, FromRow)]
struct MerchantProduct {
    id: i32,
    merchant_id: Option<Uuid>,
    name: String,
    sku: String,
    price_cents: i64,
    currency: String,
    created_at: OffsetDateTime,
}

#[derive(Serialize, Deserialize, FromRow)]
struct MerchantOrder {
    id: i32,
    merchant_id: Option<Uuid>,
    customer: String,
    status: String,
    channel: String,
    external_order_ref: Option<String>,
    ship_to: Option<serde_json::Value>,
    created_at: OffsetDateTime,
}

#[derive(Serialize, Deserialize, FromRow)]
struct OrderItemRow {
    id: Uuid,
    order_id: i32,
    product_id: i32,
    sku_snapshot: String,
    name_snapshot: String,
    quantity: i32,
    unit_price_cents: i64,
    currency: String,
    created_at: OffsetDateTime,
}

#[derive(Serialize, Deserialize, FromRow)]
struct InventoryRow {
    id: Uuid,
    warehouse_id: Uuid,
    merchant_id: Uuid,
    product_id: i32,
    on_hand: i32,
    reserved: i32,
    updated_at: OffsetDateTime,
}

#[derive(Serialize, Deserialize, FromRow)]
struct TaskRow {
    id: Uuid,
    warehouse_id: Uuid,
    task_type: String,
    status: String,
    priority: i32,
    assigned_to: Option<Uuid>,
    related_order_id: Option<i32>,
    payload: serde_json::Value,
    created_at: OffsetDateTime,
    completed_at: Option<OffsetDateTime>,
}

#[derive(Serialize, Deserialize, FromRow)]
struct WarehouseRow {
    id: Uuid,
    tenant_id: Uuid,
    name: String,
    code: Option<String>,
    address_line_1: Option<String>,
    address_line_2: Option<String>,
    city: Option<String>,
    region: Option<String>,
    country: Option<String>,
    postal_code: Option<String>,
    lat: Option<f64>,
    lng: Option<f64>,
    area_m2: Option<i32>,
    workers_count: Option<i32>,
    cold_chain_supported: bool,
    metadata: serde_json::Value,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

// Public marketing locations (editable by SUPERADMIN)
#[derive(Serialize, Deserialize, FromRow)]
struct PublicLocationRow {
    id: Uuid,
    tenant_id: Uuid,
    name: String,
    city: String,
    region: Option<String>,
    country: String,
    lat: f64,
    lng: f64,
    is_active: bool,
    sort_order: i32,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

#[derive(Serialize)]
struct PublicLocationPublic {
    id: Uuid,
    name: String,
    city: String,
    region: Option<String>,
    country: String,
    lat: f64,
    lng: f64,
}

#[derive(Deserialize)]
struct AdminCreatePublicLocation {
    name: String,
    city: String,
    region: Option<String>,
    country: Option<String>,
    lat: f64,
    lng: f64,
    is_active: Option<bool>,
    sort_order: Option<i32>,
}

#[derive(Deserialize)]
struct AdminUpdatePublicLocation {
    name: Option<String>,
    city: Option<String>,
    region: Option<String>,
    country: Option<String>,
    lat: Option<f64>,
    lng: Option<f64>,
    is_active: Option<bool>,
    sort_order: Option<i32>,
}

// Public marketing homepage content (editable by SUPERADMIN)
#[derive(Serialize, Deserialize, FromRow)]
struct PublicHomeContentRow {
    tenant_id: Uuid,
    content: serde_json::Value,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

#[derive(Deserialize)]
struct AdminUpsertHomeContent {
    content: serde_json::Value,
}

// Warehouse staff (admin)
#[derive(Serialize, Deserialize, FromRow)]
struct WarehouseStaffRow {
    user_id: Uuid,
    email: String,
    role: String,
    warehouse_id: Uuid,
    job_title: Option<String>,
    active: bool,
    created_at: OffsetDateTime,
}

#[derive(Deserialize)]
struct AdminCreateWarehouseStaff {
    email: String,
    password: String,
    role: String,
    job_title: Option<String>,
}

#[derive(Deserialize)]
struct AdminUpdateWarehouseStaff {
    active: bool,
    job_title: Option<String>,
}

#[derive(Deserialize)]
struct AdminResetWarehouseStaffPassword {
    password: String,
}

// Sipariş Takip Olayı
#[derive(Serialize, Deserialize, FromRow)]
struct OrderTrackingEvent {
    id: i32,
    order_id: i32,
    status: String,
    location: String,
    created_at: OffsetDateTime,
}

// Frontend'den gelen veri tipleri
#[derive(Deserialize)]
struct CreateProduct {
    name: String,
    sku: String,
    stock: i32,
}

#[derive(Deserialize)]
struct CreateOrder {
    product_id: i32,
    customer: String,
    quantity: i32,
}

#[derive(Deserialize)]
struct UpdateStock {
    amount: i32,
}

#[derive(Deserialize)]
struct CreateTrackingEvent {
    status: String,
    location: String,
}

#[derive(Deserialize)]
struct CreateMerchantProduct {
    name: String,
    sku: String,
    price_cents: Option<i64>,
    currency: Option<String>,
}

#[derive(Deserialize)]
struct UpdateMerchantProduct {
    name: Option<String>,
    price_cents: Option<i64>,
    currency: Option<String>,
}

#[derive(Deserialize)]
struct CreateMerchantOrderItem {
    product_id: i32,
    quantity: i32,
}

#[derive(Deserialize)]
struct CreateMerchantOrderRequest {
    customer: String,
    items: Vec<CreateMerchantOrderItem>,
    ship_to: Option<serde_json::Value>,
    channel: Option<String>,
    external_order_ref: Option<String>,
}

#[derive(Serialize)]
struct MerchantOrderWithItems {
    order: MerchantOrder,
    items: Vec<OrderItemRow>,
    allocated_warehouse_id: Option<Uuid>,
}

#[derive(Deserialize)]
struct CreateWarehouseRequest {
    name: String,
    code: Option<String>,
    address_line_1: Option<String>,
    address_line_2: Option<String>,
    city: Option<String>,
    region: Option<String>,
    country: Option<String>,
    postal_code: Option<String>,
    lat: Option<f64>,
    lng: Option<f64>,
    area_m2: Option<i32>,
    workers_count: Option<i32>,
    cold_chain_supported: Option<bool>,
    metadata: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct CreateInventoryAdjustment {
    product_id: i32,
    merchant_id: Uuid,
    quantity_delta: i32,
    notes: Option<String>,
}

// --- Auth DTO'ları ---
#[derive(Deserialize)]
struct SignupRequest {
    email: String,
    password: String,
    role: Option<String>,
    company_name: Option<String>,
}

#[derive(Deserialize)]
struct LoginRequest {
    email: String,
    password: String,
}

#[derive(Deserialize)]
struct RefreshRequest {
    refresh_token: String,
}

#[derive(Serialize)]
struct AuthTokens {
    access_token: String,
    refresh_token: String,
}

#[derive(Serialize)]
struct AuthResponse {
    user: PublicUser,
    tokens: AuthTokens,
}

#[derive(Serialize, Deserialize)]
struct Claims {
    sub: String,
    tenant_id: String,
    role: String,
    warehouse_id: Option<String>,
    merchant_id: Option<String>,
    exp: usize,
}

// --- Hata Yönetimi ---
#[derive(Debug, Serialize)]
struct ErrorResponse {
    message: String,
}

#[derive(Debug)]
enum ApiError {
    BadRequest(&'static str),
    Unauthorized(&'static str),
    Forbidden(&'static str),
    NotFound(&'static str),
    Conflict(&'static str),
    Internal(String),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> axum::response::Response {
        let (status, message) = match self {
            ApiError::BadRequest(msg) => (StatusCode::BAD_REQUEST, msg.to_string()),
            ApiError::Unauthorized(msg) => (StatusCode::UNAUTHORIZED, msg.to_string()),
            ApiError::Forbidden(msg) => (StatusCode::FORBIDDEN, msg.to_string()),
            ApiError::NotFound(msg) => (StatusCode::NOT_FOUND, msg.to_string()),
            ApiError::Conflict(msg) => (StatusCode::CONFLICT, msg.to_string()),
            ApiError::Internal(msg) => (StatusCode::INTERNAL_SERVER_ERROR, msg),
        };

        (status, Json(ErrorResponse { message })).into_response()
    }
}

type ApiResult<T> = Result<Json<T>, ApiError>;

// --- Authenticated User Extractor ---
struct AuthUser {
    user_id: Uuid,
    tenant_id: Uuid,
    role: String,
    warehouse_id: Option<Uuid>,
    merchant_id: Option<Uuid>,
}

impl FromRequestParts<AppState> for AuthUser
{
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let header_value = parts
            .headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|h| h.to_str().ok())
            .ok_or(ApiError::Unauthorized("Bearer token gerekli"))?;

        let token = header_value
            .strip_prefix("Bearer ")
            .ok_or(ApiError::Unauthorized("Geçersiz Authorization formatı"))?;

        let decoded = jsonwebtoken::decode::<Claims>(
            token,
            &DecodingKey::from_secret(state.jwt_secret.as_bytes()),
            &Validation::default(),
        )
        .map_err(|_| ApiError::Unauthorized("Token doğrulanamadı"))?;

        let claims = decoded.claims;

        let user_id = Uuid::parse_str(&claims.sub)
            .map_err(|_| ApiError::Unauthorized("Geçersiz kullanıcı"))?;
        let tenant_id = Uuid::parse_str(&claims.tenant_id)
            .map_err(|_| ApiError::Unauthorized("Geçersiz tenant"))?;

        let warehouse_id = match claims.warehouse_id {
            Some(v) => Some(Uuid::parse_str(&v).map_err(|_| ApiError::Unauthorized("Geçersiz warehouse"))?),
            None => None,
        };

        let merchant_id = match claims.merchant_id {
            Some(v) => Some(Uuid::parse_str(&v).map_err(|_| ApiError::Unauthorized("Geçersiz merchant"))?),
            None => None,
        };

        Ok(AuthUser {
            user_id,
            tenant_id,
            role: claims.role,
            warehouse_id,
            merchant_id,
        })
    }
}

fn ensure_role(user: &AuthUser, allowed: &[&str]) -> Result<(), ApiError> {
    if allowed.iter().any(|r| r == &user.role) {
        Ok(())
    } else {
        Err(ApiError::Forbidden("Yetkisiz rol"))
    }
}

fn require_merchant_id(user: &AuthUser) -> Result<Uuid, ApiError> {
    if user.role != "MERCHANT" {
        return Err(ApiError::Forbidden("Merchant endpoint"));
    }
    user.merchant_id
        .ok_or(ApiError::Forbidden("Merchant scope gerekli"))
}

fn require_warehouse_scope(user: &AuthUser, warehouse_id: Uuid) -> Result<(), ApiError> {
    if user.role != "WM" && user.role != "WO" && user.role != "SUPERADMIN" {
        return Err(ApiError::Forbidden("Warehouse endpoint"));
    }
    if user.role == "SUPERADMIN" {
        return Ok(());
    }
    match user.warehouse_id {
        Some(w) if w == warehouse_id => Ok(()),
        _ => Err(ApiError::Forbidden("Warehouse scope uyumsuz")),
    }
}

async fn audit_log(
    pool: &PgPool,
    tenant_id: Uuid,
    actor_user_id: Uuid,
    actor_role: &str,
    scope_type: &str,
    scope_id: Option<String>,
    action: &str,
    entity_type: &str,
    entity_id: Option<String>,
    before: Option<serde_json::Value>,
    after: Option<serde_json::Value>,
) {
    let _ = sqlx::query(
        "INSERT INTO audit_logs (tenant_id, actor_user_id, actor_role, scope_type, scope_id, action, entity_type, entity_id, before, after)\
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)"
    )
    .bind(tenant_id)
    .bind(actor_user_id)
    .bind(actor_role)
    .bind(scope_type)
    .bind(scope_id)
    .bind(action)
    .bind(entity_type)
    .bind(entity_id)
    .bind(before)
    .bind(after)
    .execute(pool)
    .await;
}

fn to_public_user(user: &User) -> PublicUser {
    PublicUser {
        id: user.id,
        tenant_id: user.tenant_id,
        email: user.email.clone(),
        role: user.role.clone(),
        warehouse_id: user.warehouse_id,
        merchant_id: user.merchant_id,
    }
}

fn generate_access_claims(user: &User, exp: usize) -> Claims {
    Claims {
        sub: user.id.to_string(),
        tenant_id: user.tenant_id.to_string(),
        role: user.role.clone(),
        warehouse_id: user.warehouse_id.map(|v| v.to_string()),
        merchant_id: user.merchant_id.map(|v| v.to_string()),
        exp,
    }
}

fn sign_token(claims: &Claims, secret: &str) -> Result<String, ApiError> {
    jsonwebtoken::encode(
        &Header::default(),
        claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )
    .map_err(|e| ApiError::Internal(format!("Token oluşturulamadı: {}", e)))
}

fn generate_tokens(user: &User, state: &AppState) -> Result<(String, String, OffsetDateTime), ApiError> {
    let now = OffsetDateTime::now_utc();
    let access_exp = now + Duration::minutes(state.access_token_minutes);
    let refresh_exp = now + Duration::days(state.refresh_token_days);

    let access_claims = generate_access_claims(user, access_exp.unix_timestamp() as usize);
    let access_token = sign_token(&access_claims, &state.jwt_secret)?;

    let refresh_claims = generate_access_claims(user, refresh_exp.unix_timestamp() as usize);
    let refresh_jwt = sign_token(&refresh_claims, &state.jwt_secret)?;

    Ok((access_token, refresh_jwt, refresh_exp))
}

async fn persist_refresh_token(pool: &PgPool, token: &str, user_id: Uuid, expires_at: OffsetDateTime) -> Result<(), ApiError> {
    sqlx::query(
        "INSERT INTO refresh_tokens (token, user_id, expires_at) VALUES ($1, $2, $3)"
    )
    .bind(token)
    .bind(user_id)
    .bind(expires_at)
    .execute(pool)
    .await
    .map(|_| ())
    .map_err(|e| ApiError::Internal(format!("Refresh token kaydedilemedi: {}", e)))
}

async fn delete_refresh_token(pool: &PgPool, token: &str) -> Result<(), ApiError> {
    sqlx::query("DELETE FROM refresh_tokens WHERE token = $1")
        .bind(token)
        .execute(pool)
        .await
        .map(|_| ())
        .map_err(|e| ApiError::Internal(format!("Refresh token silinemedi: {}", e)))
}

async fn fetch_refresh_owner(pool: &PgPool, token: &str) -> Result<(Uuid, OffsetDateTime), ApiError> {
    let row = sqlx::query_as::<_, (Uuid, OffsetDateTime)>(
        "SELECT user_id, expires_at FROM refresh_tokens WHERE token = $1"
    )
    .bind(token)
    .fetch_optional(pool)
    .await
    .map_err(|e| ApiError::Internal(format!("Refresh token okunamadı: {}", e)))?;

    row.ok_or(ApiError::Unauthorized("Geçersiz refresh token"))
}

async fn fetch_user_by_email(pool: &PgPool, email: &str) -> Result<User, ApiError> {
    sqlx::query_as::<_, User>(
        "SELECT id, tenant_id, email, password_hash, role::TEXT as role, warehouse_id, merchant_id, created_at FROM users WHERE email = $1"
    )
    .bind(email)
    .fetch_one(pool)
    .await
    .map_err(|_| ApiError::Unauthorized("Kullanıcı bulunamadı"))
}

async fn fetch_user_by_id(pool: &PgPool, user_id: Uuid) -> Result<User, ApiError> {
    sqlx::query_as::<_, User>(
        "SELECT id, tenant_id, email, password_hash, role::TEXT as role, warehouse_id, merchant_id, created_at FROM users WHERE id = $1"
    )
    .bind(user_id)
    .fetch_one(pool)
    .await
    .map_err(|_| ApiError::Unauthorized("Kullanıcı bulunamadı"))
}

fn normalize_role(input: Option<String>) -> Result<String, ApiError> {
    let role = input.unwrap_or_else(|| "MERCHANT".to_string()).to_uppercase();
    match role.as_str() {
        "SUPERADMIN" | "TENANT" | "WM" | "WO" | "MERCHANT" => Ok(role),
        _ => Err(ApiError::BadRequest("Geçersiz rol")),
    }
}

async fn seed_dev_superadmin(pool: &PgPool) {
    // Only seed in debug builds to avoid shipping default credentials.
    if !cfg!(debug_assertions) {
        return;
    }

    // Allow disabling explicitly.
    if std::env::var("DEV_SEED_SUPERADMIN")
        .ok()
        .as_deref()
        == Some("0")
    {
        return;
    }

    let email = std::env::var("DEV_SUPERADMIN_EMAIL").unwrap_or_else(|_| "admin@shipfex.com".to_string());
    let password = std::env::var("DEV_SUPERADMIN_PASSWORD").unwrap_or_else(|_| "admin123".to_string());

    let existing: Result<Option<Uuid>, sqlx::Error> = sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
        .bind(&email)
        .fetch_optional(pool)
        .await;

    let Ok(None) = existing else {
        // If user exists (or query failed), do not block startup.
        return;
    };

    let password_hash = match hash(&password, 12) {
        Ok(v) => v,
        Err(_) => return,
    };

    let inserted = sqlx::query(
        "INSERT INTO users (tenant_id, email, password_hash, role) VALUES ($1, $2, $3, $4::user_role)",
    )
    .bind(*DEFAULT_TENANT_ID)
    .bind(&email)
    .bind(password_hash)
    .bind("SUPERADMIN")
    .execute(pool)
    .await;

    if inserted.is_ok() {
        println!(
            ">> ✅ Dev SUPERADMIN seeded: email={} password={} (override via DEV_SUPERADMIN_EMAIL/DEV_SUPERADMIN_PASSWORD; disable via DEV_SEED_SUPERADMIN=0)",
            email, password
        );
    }
}

#[tokio::main]
async fn main() {
    // 1. Logları başlat
    tracing_subscriber::fmt::init();
    if dotenvy::from_path(format!("{}/.env", env!("CARGO_MANIFEST_DIR"))).is_err() {
        let _ = dotenvy::dotenv();
    }

    // 2. Veritabanı Bağlantısı
    let db_url = std::env::var("DATABASE_URL").expect("DATABASE_URL yok! .env dosyasını kontrol et.");
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&db_url)
        .await
        .expect("DB Bağlantı Hatası: Docker çalışıyor mu?");

    println!(">> ✅ Veritabanı Bağlı!");
    // 3. Migrasyonları çalıştır (migrations klasöründeki SQL dosyaları)
    migrate!("./migrations")
        .run(&pool)
        .await
        .expect("Migrasyonlar çalıştırılamadı");

    // Dev quality-of-life: create a default SUPERADMIN user so the UI can log in immediately.
    seed_dev_superadmin(&pool).await;

    let jwt_secret = std::env::var("JWT_SECRET").expect("JWT_SECRET yok! .env dosyasını kontrol et.");
    let access_token_minutes = std::env::var("ACCESS_TOKEN_MINUTES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(60);
    let refresh_token_days = std::env::var("REFRESH_TOKEN_DAYS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(7);

    let state = AppState {
        db: pool,
        jwt_secret: Arc::new(jwt_secret),
        access_token_minutes,
        refresh_token_days,
    };

    // 4. CORS (Güvenlik) Ayarları
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([Method::GET, Method::POST, Method::DELETE, Method::PATCH])
        .allow_headers(Any);

    // 5. Rotalar
    let app = Router::new()
        .route("/", get(health_check))
        // Public marketing data
        .route("/public/locations", get(public_list_locations))
        .route("/public/home-content", get(public_get_home_content))
        // Auth
        .route("/auth/signup", post(signup))
        .route("/auth/login", post(login))
        .route("/auth/refresh", post(refresh))
        .route("/auth/logout", post(logout))
        .route("/auth/me", get(get_current_user))
        // Merchant (scoped)
        .route("/merchant/products", get(merchant_list_products))
        .route("/merchant/products", post(merchant_create_product))
        .route("/merchant/products/{id}", get(merchant_get_product))
        .route("/merchant/products/{id}", patch(merchant_update_product))
        .route("/merchant/products/{id}", delete(merchant_delete_product))
        .route("/merchant/inventory", get(merchant_inventory_summary))
        .route("/merchant/orders", get(merchant_list_orders))
        .route("/merchant/orders", post(merchant_create_order))
        .route("/merchant/orders/{id}", get(merchant_get_order))
        // Warehouse (scoped)
        .route("/warehouse/{warehouse_id}/tasks", get(warehouse_list_tasks))
        .route(
            "/warehouse/{warehouse_id}/tasks/{task_id}/assign/{user_id}",
            patch(warehouse_assign_task),
        )
        .route(
            "/warehouse/{warehouse_id}/tasks/{task_id}/complete",
            patch(warehouse_complete_task),
        )
        .route(
            "/warehouse/{warehouse_id}/inventory/adjustments",
            post(warehouse_inventory_adjust),
        )
        // Admin (system owner)
        .route("/admin/warehouses", get(admin_list_warehouses))
        .route("/admin/warehouses", post(admin_create_warehouse))
        .route("/admin/warehouses/{warehouse_id}", delete(admin_delete_warehouse))
        .route(
            "/admin/warehouses/{warehouse_id}/staff",
            get(admin_list_warehouse_staff),
        )
        .route(
            "/admin/warehouses/{warehouse_id}/staff",
            post(admin_create_warehouse_staff),
        )
        .route(
            "/admin/warehouses/{warehouse_id}/staff/{user_id}",
            patch(admin_update_warehouse_staff),
        )
        .route(
            "/admin/warehouses/{warehouse_id}/staff/{user_id}/reset-password",
            post(admin_reset_warehouse_staff_password),
        )
        .route("/admin/home-content", get(admin_get_home_content))
        .route("/admin/home-content", patch(admin_upsert_home_content))
        .route("/admin/public-locations", get(admin_list_public_locations))
        .route("/admin/public-locations", post(admin_create_public_location))
        .route("/admin/public-locations/{id}", patch(admin_update_public_location))
        .route("/admin/public-locations/{id}", delete(admin_delete_public_location))
        // Ürün Rotaları
        .route("/products", get(list_products))
        .route("/products", post(add_product))
        .route("/products/{id}", delete(delete_product))      // Ürünü siler (Siparişleriyle beraber)
        .route("/products/{id}/stock", patch(update_stock))   // Stok günceller
        // Sipariş Rotaları
        .route("/orders", post(create_order))                 // Sipariş oluşturur (Stok düşer)
        .route("/orders", get(list_orders))                   // Siparişleri listeler
        .route("/orders/{id}", delete(delete_order))          // Siparişi iptal eder (Stok iade eder)
        .route("/orders/{id}/tracking", get(list_order_tracking))
        .route("/orders/{id}/tracking", post(add_order_tracking))
        .layer(cors)
        .with_state(state);

    // 6. Başlat
    // Varsayılan: 127.0.0.1:3000
    // Override: HOST=0.0.0.0 PORT=3001
    let host = std::env::var("HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse::<u16>().ok())
        .unwrap_or(3000);

    let ip: std::net::IpAddr = host
        .parse()
        .unwrap_or(std::net::IpAddr::from([127, 0, 0, 1]));
    let addr = SocketAddr::from((ip, port));

    println!(">> Shipfex Lojistik Sistemi Hazır: http://{}", addr);

    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) => {
            if e.kind() == std::io::ErrorKind::AddrInUse {
                eprintln!(
                    "!! PORT zaten kullanımda: {}\n   Çözüm: açık olan süreci kapatın veya PORT'u değiştirin (örn. PORT=3001 cargo run)\n   Portu kim kullanıyor: lsof -nP -iTCP:{} | grep LISTEN",
                    addr, port
                );
            } else {
                eprintln!("!! Sunucu port'a bağlanamadı ({}): {}", addr, e);
            }
            return;
        }
    };

    if let Err(e) = axum::serve(listener, app).await {
        eprintln!("!! Sunucu çalışırken hata: {}", e);
    }
}

async fn health_check() -> &'static str { "Shipfex Online 🟢" }

// --- PUBLIC (MARKETING) ---

async fn public_list_locations(
    State(state): State<AppState>,
) -> ApiResult<Vec<PublicLocationPublic>> {
    fn looks_like_address_name(name: &str) -> bool {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return false;
        }

        // Heuristic: many addresses start with a number.
        if trimmed
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit())
        {
            return true;
        }

        let lower = trimmed.to_ascii_lowercase();
        // Common street tokens.
        let tokens = [
            " ave", " avenue", " st", " street", " rd", " road", " blvd", " boulevard", " dr",
            " drive", " ln", " lane", " way", " nw", " ne", " se", " sw",
        ];
        tokens.iter().any(|t| lower.contains(t))
    }

    #[derive(FromRow)]
    struct WarehousePublicFallbackRow {
        id: Uuid,
        name: String,
        code: Option<String>,
        city: String,
        region: Option<String>,
        country: String,
        lat: f64,
        lng: f64,
    }

    let wh_rows = sqlx::query_as::<_, WarehousePublicFallbackRow>(
        r#"
SELECT id,
       name,
       code,
       city,
       region,
       country,
       lat,
       lng
FROM warehouses
WHERE tenant_id = $1
  AND lat IS NOT NULL
  AND lng IS NOT NULL
  AND city IS NOT NULL
  AND country IS NOT NULL
ORDER BY city ASC, name ASC
"#,
    )
    .bind(*DEFAULT_TENANT_ID)
    .fetch_all(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Warehouses alınamadı: {}", e)))?;

    let rows = sqlx::query_as::<_, PublicLocationRow>(
        r#"
SELECT id, tenant_id, name, city, region, country, lat, lng, is_active, sort_order, created_at, updated_at
FROM public_locations
WHERE tenant_id = $1 AND is_active = TRUE
ORDER BY sort_order ASC, city ASC
"#
    )
    .bind(*DEFAULT_TENANT_ID)
    .fetch_all(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Public locations alınamadı: {}", e)))?;

    // If no marketing locations were configured, fall back to the platform warehouses.
    // This matches user expectations: warehouses created in admin should appear on the public site.
    if rows.is_empty() {
        return Ok(Json(
            wh_rows
                .into_iter()
                .map(|r| {
                    let display_name = match r.code.as_deref() {
                        Some(code) if !code.trim().is_empty() => format!("{} ({})", r.name, code),
                        _ => r.name,
                    };
                    PublicLocationPublic {
                        id: r.id,
                        name: display_name,
                        city: r.city,
                        region: r.region,
                        country: r.country,
                        lat: r.lat,
                        lng: r.lng,
                    }
                })
                .collect(),
        ));
    }

    Ok(Json(
        rows.into_iter()
            .map(|r| {
                let mut display_name = r.name;

                // If the public location name looks like an address, try to replace it
                // with the matching warehouse's professional name (+ code).
                if looks_like_address_name(&display_name) {
                    let r_city = r.city.to_ascii_lowercase();

                    // Match by same city and nearby coordinates.
                    // 0.05 degrees is a small radius; adjust if your data is less precise.
                    let mut best: Option<(&WarehousePublicFallbackRow, f64)> = None;
                    for wh in &wh_rows {
                        if wh.city.to_ascii_lowercase() != r_city {
                            continue;
                        }
                        let dlat = (wh.lat - r.lat).abs();
                        let dlng = (wh.lng - r.lng).abs();
                        if dlat > 0.05 || dlng > 0.05 {
                            continue;
                        }
                        let score = dlat + dlng;
                        match best {
                            Some((_, best_score)) if score >= best_score => {}
                            _ => best = Some((wh, score)),
                        }
                    }

                    if let Some((wh, _)) = best {
                        display_name = match wh.code.as_deref() {
                            Some(code) if !code.trim().is_empty() => format!("{} ({})", wh.name, code),
                            _ => wh.name.clone(),
                        };
                    }
                }

                PublicLocationPublic {
                    id: r.id,
                    name: display_name,
                    city: r.city,
                    region: r.region,
                    country: r.country,
                    lat: r.lat,
                    lng: r.lng,
                }
            })
            .collect(),
    ))
}

async fn public_get_home_content(
    State(state): State<AppState>,
) -> ApiResult<serde_json::Value> {
    let row = sqlx::query_as::<_, PublicHomeContentRow>(
        r#"
SELECT tenant_id, content, created_at, updated_at
FROM public_home_content
WHERE tenant_id = $1
"#,
    )
    .bind(*DEFAULT_TENANT_ID)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Home content alınamadı: {}", e)))?;

    Ok(Json(row.map(|r| r.content).unwrap_or_else(|| json!({}))))
}

// --- AUTH ---

async fn signup(
    State(state): State<AppState>,
    Json(payload): Json<SignupRequest>,
) -> ApiResult<AuthResponse> {
    if payload.password.len() < 6 {
        return Err(ApiError::BadRequest("Şifre en az 6 karakter olmalı"));
    }

    let role = normalize_role(payload.role)?;
    let password_hash = hash(&payload.password, 12)
        .map_err(|e| ApiError::Internal(format!("Şifre hashlenemedi: {}", e)))?;

    // Create user first
    let mut user = sqlx::query_as::<_, User>(
        "INSERT INTO users (tenant_id, email, password_hash, role) VALUES ($1, $2, $3, $4::user_role) RETURNING id, tenant_id, email, password_hash, role::TEXT as role, warehouse_id, merchant_id, created_at"
    )
    .bind(*DEFAULT_TENANT_ID)
    .bind(payload.email.to_lowercase())
    .bind(password_hash)
    .bind(role.clone())
    .fetch_one(&state.db)
    .await
    .map_err(|e| {
        if let Some(db_err) = e.as_database_error() {
            if db_err.message().contains("users_email_key") || db_err.message().contains("already exists") {
                return ApiError::Conflict("Email zaten kayıtlı");
            }
        }
        ApiError::Internal(format!("Kayıt başarısız: {}", e))
    })?;

    // If merchant signup, create merchant and attach merchant_id to user
    if role == "MERCHANT" {
        let merchant_name = payload.company_name.unwrap_or_else(|| "New Merchant".to_string());
        let merchant = sqlx::query_as::<_, (Uuid,)>(
            "INSERT INTO merchants (tenant_id, name, contact_email) VALUES ($1, $2, $3) RETURNING id"
        )
        .bind(*DEFAULT_TENANT_ID)
        .bind(merchant_name)
        .bind(payload.email.to_lowercase())
        .fetch_one(&state.db)
        .await
        .map_err(|e| ApiError::Internal(format!("Merchant oluşturulamadı: {}", e)))?;

        sqlx::query("UPDATE users SET merchant_id = $1 WHERE id = $2")
            .bind(merchant.0)
            .bind(user.id)
            .execute(&state.db)
            .await
            .map_err(|e| ApiError::Internal(format!("Merchant kullanıcıya bağlanamadı: {}", e)))?;

        user.merchant_id = Some(merchant.0);
    }

    let (access_token, refresh_token, refresh_exp) = generate_tokens(&user, &state)?;
    persist_refresh_token(&state.db, &refresh_token, user.id, refresh_exp).await?;

    Ok(Json(AuthResponse {
        user: to_public_user(&user),
        tokens: AuthTokens { access_token, refresh_token },
    }))
}

async fn login(
    State(state): State<AppState>,
    Json(payload): Json<LoginRequest>,
) -> ApiResult<AuthResponse> {
    let user = fetch_user_by_email(&state.db, &payload.email.to_lowercase()).await?;

    let is_valid = verify(&payload.password, &user.password_hash)
        .map_err(|_| ApiError::Unauthorized("Şifre doğrulanamadı"))?;

    if !is_valid {
        return Err(ApiError::Unauthorized("Kullanıcı adı veya şifre hatalı"));
    }

    let (access_token, refresh_token, refresh_exp) = generate_tokens(&user, &state)?;
    persist_refresh_token(&state.db, &refresh_token, user.id, refresh_exp).await?;

    Ok(Json(AuthResponse {
        user: to_public_user(&user),
        tokens: AuthTokens { access_token, refresh_token },
    }))
}

async fn refresh(
    State(state): State<AppState>,
    Json(payload): Json<RefreshRequest>,
) -> ApiResult<AuthResponse> {
    let decoded = jsonwebtoken::decode::<Claims>(
        &payload.refresh_token,
        &DecodingKey::from_secret(state.jwt_secret.as_bytes()),
        &Validation::default(),
    )
    .map_err(|_| ApiError::Unauthorized("Geçersiz refresh token"))?;

    let (owner_id, expires_at) = fetch_refresh_owner(&state.db, &payload.refresh_token).await?;

    if expires_at < OffsetDateTime::now_utc() {
        delete_refresh_token(&state.db, &payload.refresh_token).await.ok();
        return Err(ApiError::Unauthorized("Refresh token süresi doldu"));
    }

    let user = fetch_user_by_id(&state.db, owner_id).await?;

    // Güvenlik: token içindeki kullanıcı ile DB'deki eşleşiyor mu?
    if decoded.claims.sub != user.id.to_string() {
        return Err(ApiError::Unauthorized("Token kullanıcı eşleşmiyor"));
    }

    // Eski tokeni sil, yenisini ver
    delete_refresh_token(&state.db, &payload.refresh_token).await?;

    let (access_token, refresh_token, refresh_exp) = generate_tokens(&user, &state)?;
    persist_refresh_token(&state.db, &refresh_token, user.id, refresh_exp).await?;

    Ok(Json(AuthResponse {
        user: to_public_user(&user),
        tokens: AuthTokens { access_token, refresh_token },
    }))
}

async fn logout(
    State(state): State<AppState>,
    Json(payload): Json<RefreshRequest>,
) -> ApiResult<serde_json::Value> {
    delete_refresh_token(&state.db, &payload.refresh_token).await?;
    Ok(Json(json!({ "message": "Çıkış yapıldı" })))
}

async fn get_current_user(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<PublicUser> {
    // Fetch full user details from database
    let db_user = fetch_user_by_id(&state.db, user.user_id).await?;
    Ok(Json(to_public_user(&db_user)))
}

// --- ÜRÜN İŞLEMLERİ ---

async fn list_products(State(state): State<AppState>, _user: AuthUser) -> ApiResult<Vec<Product>> {
    let products = sqlx::query_as::<_, Product>(
        "SELECT id, name, sku, stock FROM products WHERE tenant_id = $1 ORDER BY id DESC"
    )
    .bind(*DEFAULT_TENANT_ID)
    .fetch_all(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Ürünler alınamadı: {}", e)))?;

    Ok(Json(products))
}

async fn add_product(
    State(state): State<AppState>,
    _user: AuthUser,
    Json(payload): Json<CreateProduct>
) -> ApiResult<Product> {
    let product = sqlx::query_as::<_, Product>(
        "INSERT INTO products (tenant_id, name, sku, stock) VALUES ($1, $2, $3, $4) RETURNING id, name, sku, stock"
    )
    .bind(*DEFAULT_TENANT_ID)
    .bind(payload.name)
    .bind(payload.sku)
    .bind(payload.stock)
    .fetch_one(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Ürün ekleme hatası: {}", e)))?;

    Ok(Json(product))
}

// Ürün Silme (Cascade Delete - Bağlı siparişleri de temizler)
async fn delete_product(
    State(state): State<AppState>,
    _user: AuthUser,
    Path(id): Path<i32>,
) -> ApiResult<String> {
    
    // Önce bu ürüne ait siparişleri temizle
    sqlx::query("DELETE FROM orders WHERE product_id = $1")
        .bind(id)
        .execute(&state.db)
        .await
        .map_err(|e| ApiError::Internal(format!("Sipariş temizleme hatası: {}", e)))?;

    // Sonra ürünü sil
    let result = sqlx::query("DELETE FROM products WHERE id = $1 AND tenant_id = $2")
        .bind(id)
        .bind(*DEFAULT_TENANT_ID)
        .execute(&state.db)
        .await
        .map_err(|e| ApiError::Internal(format!("Ürün silme hatası: {}", e)))?;
    
    if result.rows_affected() == 0 {
        return Err(ApiError::NotFound("Silinecek ürün bulunamadı"));
    }

    Ok(Json("Ürün ve geçmiş siparişleri başarıyla silindi.".to_string()))
}

// Stok Güncelleme (Negatif Stok Korumalı)
async fn update_stock(
    State(state): State<AppState>,
    _user: AuthUser,
    Path(id): Path<i32>,
    Json(payload): Json<UpdateStock>,
) -> ApiResult<Product> {
    
    // Mevcut stogu kontrol et
    let product: Product = sqlx::query_as(
        "SELECT id, name, sku, stock FROM products WHERE id = $1 AND tenant_id = $2"
    )
        .bind(id)
        .bind(*DEFAULT_TENANT_ID)
        .fetch_one(&state.db)
        .await
        .map_err(|_| ApiError::NotFound("Ürün bulunamadı"))?;

    if product.stock + payload.amount < 0 {
        return Err(ApiError::BadRequest("Stok 0'dan aşağı düşemez!"));
    }

    let updated_product = sqlx::query_as::<_, Product>(
        "UPDATE products SET stock = stock + $1 WHERE id = $2 AND tenant_id = $3 RETURNING id, name, sku, stock"
    )
    .bind(payload.amount)
    .bind(id)
    .bind(*DEFAULT_TENANT_ID)
    .fetch_one(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Güncelleme hatası: {}", e)))?;

    Ok(Json(updated_product))
}

// --- SİPARİŞ İŞLEMLERİ ---

async fn list_orders(State(state): State<AppState>, _user: AuthUser) -> ApiResult<Vec<Order>> {
    let orders = sqlx::query_as::<_, Order>(
        "SELECT id, product_id, customer, quantity, status FROM orders WHERE tenant_id = $1 ORDER BY id DESC"
    )
    .bind(*DEFAULT_TENANT_ID)
    .fetch_all(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Siparişler alınamadı: {}", e)))?;

    Ok(Json(orders))
}

// Sipariş Oluştur (Transaction: Stok Düşer)
async fn create_order(
    State(state): State<AppState>,
    _user: AuthUser,
    Json(payload): Json<CreateOrder>,
) -> ApiResult<Order> {
    
    let mut tx = state.db.begin().await.map_err(|_| ApiError::Internal("DB Hatası".to_string()))?;

    // 1. Stok yeterli mi?
    let product: Product = sqlx::query_as(
        "SELECT id, name, sku, stock FROM products WHERE id = $1 AND tenant_id = $2"
    )
        .bind(payload.product_id)
        .bind(*DEFAULT_TENANT_ID)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| ApiError::NotFound("Ürün bulunamadı"))?;

    if product.stock < payload.quantity {
        return Err(ApiError::BadRequest("YETERSİZ STOK! Sipariş oluşturulamaz."));
    }

    // 2. Stoğu düş
    sqlx::query("UPDATE products SET stock = stock - $1 WHERE id = $2")
        .bind(payload.quantity)
        .bind(payload.product_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| ApiError::Internal("Stok düşülemedi".to_string()))?;

    // 3. Siparişi kaydet
    let order = sqlx::query_as::<_, Order>(
        "INSERT INTO orders (tenant_id, product_id, customer, quantity) VALUES ($1, $2, $3, $4) RETURNING id, product_id, customer, quantity, status"
    )
    .bind(*DEFAULT_TENANT_ID)
    .bind(payload.product_id)
    .bind(payload.customer)
    .bind(payload.quantity)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| ApiError::Internal("Sipariş kaydedilemedi".to_string()))?;

    tx.commit().await.map_err(|_| ApiError::Internal("İşlem onaylanamadı".to_string()))?;

    Ok(Json(order))
}

// Sipariş İptali (Transaction: Stok İade Edilir)
async fn delete_order(
    State(state): State<AppState>,
    _user: AuthUser,
    Path(id): Path<i32>,
) -> ApiResult<String> {
    
    let mut tx = state.db.begin().await.map_err(|_| ApiError::Internal("DB Başlatma Hatası".to_string()))?;

    // 1. Siparişi bul
    let order: Order = sqlx::query_as(
        "SELECT id, product_id, customer, quantity, status FROM orders WHERE id = $1 AND tenant_id = $2"
    )
        .bind(id)
        .bind(*DEFAULT_TENANT_ID)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| ApiError::NotFound("Sipariş bulunamadı"))?;

    // 2. Stoğu iade et
    sqlx::query("UPDATE products SET stock = stock + $1 WHERE id = $2")
        .bind(order.quantity)
        .bind(order.product_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| ApiError::Internal("Stok iade edilemedi".to_string()))?;

    // 3. Siparişi sil
    sqlx::query("DELETE FROM orders WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|_| ApiError::Internal("Sipariş silinemedi".to_string()))?;

    tx.commit().await.map_err(|_| ApiError::Internal("İşlem onaylanamadı".to_string()))?;

    Ok(Json(format!("Sipariş #{} iptal edildi ve stok iade edildi.", id)))
}

// Sipariş takip listesini getir
async fn list_order_tracking(
    State(state): State<AppState>,
    _user: AuthUser,
    Path(id): Path<i32>,
) -> ApiResult<Vec<OrderTrackingEvent>> {
    let events = sqlx::query_as::<_, OrderTrackingEvent>(
        "SELECT id, order_id, status, location, created_at FROM order_tracking_events WHERE order_id = $1 AND tenant_id = $2 ORDER BY created_at DESC"
    )
    .bind(id)
    .bind(*DEFAULT_TENANT_ID)
    .fetch_all(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Takip kayıtları alınamadı: {}", e)))?;

    Ok(Json(events))
}

// Siparişe takip olayı ekle
async fn add_order_tracking(
    State(state): State<AppState>,
    _user: AuthUser,
    Path(id): Path<i32>,
    Json(payload): Json<CreateTrackingEvent>,
) -> ApiResult<OrderTrackingEvent> {
    // Sipariş var mı ve aynı tenant mı?
    let order: Order = sqlx::query_as(
        "SELECT id, product_id, customer, quantity, status FROM orders WHERE id = $1 AND tenant_id = $2"
    )
    .bind(id)
    .bind(*DEFAULT_TENANT_ID)
    .fetch_one(&state.db)
    .await
    .map_err(|_| ApiError::NotFound("Sipariş bulunamadı"))?;

    let event = sqlx::query_as::<_, OrderTrackingEvent>(
        "INSERT INTO order_tracking_events (tenant_id, order_id, status, location) VALUES ($1, $2, $3, $4) RETURNING id, order_id, status, location, created_at"
    )
    .bind(*DEFAULT_TENANT_ID)
    .bind(order.id)
    .bind(payload.status)
    .bind(payload.location)
    .fetch_one(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Takip kaydı eklenemedi: {}", e)))?;

    Ok(Json(event))
}

// =========================
// NEW SCOPED API (v1)
// =========================

// --- MERCHANT ---

async fn merchant_list_products(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Vec<MerchantProduct>> {
    let merchant_id = require_merchant_id(&user)?;

    let items = sqlx::query_as::<_, MerchantProduct>(
        "SELECT id, merchant_id, name, sku, price_cents, currency, created_at\
         FROM products\
         WHERE tenant_id = $1 AND merchant_id = $2\
         ORDER BY created_at DESC"
    )
    .bind(user.tenant_id)
    .bind(merchant_id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Ürünler alınamadı: {}", e)))?;

    Ok(Json(items))
}

async fn merchant_create_product(
    State(state): State<AppState>,
    user: AuthUser,
    Json(payload): Json<CreateMerchantProduct>,
) -> ApiResult<MerchantProduct> {
    let merchant_id = require_merchant_id(&user)?;

    if payload.sku.trim().is_empty() || payload.name.trim().is_empty() {
        return Err(ApiError::BadRequest("SKU ve isim gerekli"));
    }

    let price_cents = payload.price_cents.unwrap_or(0);
    let currency = payload.currency.unwrap_or_else(|| "USD".to_string());

    let created = sqlx::query_as::<_, MerchantProduct>(
        "INSERT INTO products (tenant_id, merchant_id, name, sku, stock, price_cents, currency)\
         VALUES ($1,$2,$3,$4,0,$5,$6)\
         RETURNING id, merchant_id, name, sku, price_cents, currency, created_at"
    )
    .bind(user.tenant_id)
    .bind(merchant_id)
    .bind(payload.name)
    .bind(payload.sku)
    .bind(price_cents)
    .bind(currency)
    .fetch_one(&state.db)
    .await
    .map_err(|e| {
        if let Some(db_err) = e.as_database_error() {
            if db_err.message().contains("products_tenant_sku") {
                return ApiError::Conflict("SKU zaten kayıtlı");
            }
        }
        ApiError::Internal(format!("Ürün eklenemedi: {}", e))
    })?;

    audit_log(
        &state.db,
        user.tenant_id,
        user.user_id,
        &user.role,
        "MERCHANT",
        Some(merchant_id.to_string()),
        "CREATE_PRODUCT",
        "product",
        Some(created.id.to_string()),
        None,
        Some(json!({"id": created.id, "sku": created.sku, "name": created.name})),
    )
    .await;

    Ok(Json(created))
}

async fn merchant_get_product(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<i32>,
) -> ApiResult<MerchantProduct> {
    let merchant_id = require_merchant_id(&user)?;

    let item = sqlx::query_as::<_, MerchantProduct>(
        "SELECT id, merchant_id, name, sku, price_cents, currency, created_at\
         FROM products\
         WHERE tenant_id = $1 AND merchant_id = $2 AND id = $3"
    )
    .bind(user.tenant_id)
    .bind(merchant_id)
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Ürün alınamadı: {}", e)))?
    .ok_or(ApiError::NotFound("Ürün bulunamadı"))?;

    Ok(Json(item))
}

async fn merchant_update_product(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<i32>,
    Json(payload): Json<UpdateMerchantProduct>,
) -> ApiResult<MerchantProduct> {
    let merchant_id = require_merchant_id(&user)?;

    let before = sqlx::query_as::<_, MerchantProduct>(
        "SELECT id, merchant_id, name, sku, price_cents, currency, created_at\
         FROM products\
         WHERE tenant_id = $1 AND merchant_id = $2 AND id = $3"
    )
    .bind(user.tenant_id)
    .bind(merchant_id)
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Ürün alınamadı: {}", e)))?
    .ok_or(ApiError::NotFound("Ürün bulunamadı"))?;

    let updated = sqlx::query_as::<_, MerchantProduct>(
        "UPDATE products\
         SET name = COALESCE($1, name),\
             price_cents = COALESCE($2, price_cents),\
             currency = COALESCE($3, currency)\
         WHERE tenant_id = $4 AND merchant_id = $5 AND id = $6\
         RETURNING id, merchant_id, name, sku, price_cents, currency, created_at"
    )
    .bind(payload.name)
    .bind(payload.price_cents)
    .bind(payload.currency)
    .bind(user.tenant_id)
    .bind(merchant_id)
    .bind(id)
    .fetch_one(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Ürün güncellenemedi: {}", e)))?;

    audit_log(
        &state.db,
        user.tenant_id,
        user.user_id,
        &user.role,
        "MERCHANT",
        Some(merchant_id.to_string()),
        "UPDATE_PRODUCT",
        "product",
        Some(id.to_string()),
        Some(json!({"name": before.name, "price_cents": before.price_cents, "currency": before.currency})),
        Some(json!({"name": updated.name, "price_cents": updated.price_cents, "currency": updated.currency})),
    )
    .await;

    Ok(Json(updated))
}

async fn merchant_delete_product(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<i32>,
) -> ApiResult<serde_json::Value> {
    let merchant_id = require_merchant_id(&user)?;

    let res = sqlx::query(
        "DELETE FROM products WHERE tenant_id = $1 AND merchant_id = $2 AND id = $3"
    )
    .bind(user.tenant_id)
    .bind(merchant_id)
    .bind(id)
    .execute(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Ürün silinemedi: {}", e)))?;

    if res.rows_affected() == 0 {
        return Err(ApiError::NotFound("Ürün bulunamadı"));
    }

    audit_log(
        &state.db,
        user.tenant_id,
        user.user_id,
        &user.role,
        "MERCHANT",
        Some(merchant_id.to_string()),
        "DELETE_PRODUCT",
        "product",
        Some(id.to_string()),
        None,
        None,
    )
    .await;

    Ok(Json(json!({"ok": true})))
}

async fn merchant_inventory_summary(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<serde_json::Value> {
    let merchant_id = require_merchant_id(&user)?;

    let rows = sqlx::query(
        r#"
        SELECT warehouse_id,
               COUNT(*)::int as sku_count,
               COALESCE(SUM(on_hand),0)::int as on_hand,
               COALESCE(SUM(reserved),0)::int as reserved
        FROM inventory
        WHERE tenant_id = $1 AND merchant_id = $2
        GROUP BY warehouse_id
        ORDER BY warehouse_id
        "#
    )
    .bind(user.tenant_id)
    .bind(merchant_id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Inventory alınamadı: {}", e)))?;

    let mapped: Vec<serde_json::Value> = rows
        .into_iter()
        .map(|r| {
            let warehouse_id: Uuid = r.get("warehouse_id");
            let sku_count: i32 = r.get("sku_count");
            let on_hand: i32 = r.get("on_hand");
            let reserved: i32 = r.get("reserved");
            json!({
                "warehouse_id": warehouse_id,
                "sku_count": sku_count,
                "on_hand": on_hand,
                "reserved": reserved,
                "available": on_hand - reserved
            })
        })
        .collect();

    Ok(Json(json!({"merchant_id": merchant_id, "warehouses": mapped})))
}

async fn merchant_list_orders(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Vec<MerchantOrder>> {
    let merchant_id = require_merchant_id(&user)?;

    let rows = sqlx::query_as::<_, MerchantOrder>(
        "SELECT id, merchant_id, customer, status, channel::text as channel, external_order_ref, ship_to, created_at\
         FROM orders\
         WHERE tenant_id = $1 AND merchant_id = $2\
         ORDER BY created_at DESC"
    )
    .bind(user.tenant_id)
    .bind(merchant_id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Siparişler alınamadı: {}", e)))?;

    Ok(Json(rows))
}

async fn merchant_get_order(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<i32>,
) -> ApiResult<MerchantOrderWithItems> {
    let merchant_id = require_merchant_id(&user)?;

    let order = sqlx::query_as::<_, MerchantOrder>(
        "SELECT id, merchant_id, customer, status, channel::text as channel, external_order_ref, ship_to, created_at\
         FROM orders\
         WHERE tenant_id = $1 AND merchant_id = $2 AND id = $3"
    )
    .bind(user.tenant_id)
    .bind(merchant_id)
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Sipariş alınamadı: {}", e)))?
    .ok_or(ApiError::NotFound("Sipariş bulunamadı"))?;

    let items = sqlx::query_as::<_, OrderItemRow>(
        "SELECT id, order_id, product_id, sku_snapshot, name_snapshot, quantity, unit_price_cents, currency, created_at\
         FROM order_items\
         WHERE tenant_id = $1 AND order_id = $2\
         ORDER BY created_at ASC"
    )
    .bind(user.tenant_id)
    .bind(id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Order items alınamadı: {}", e)))?;

    let allocated_warehouse_id: Option<Uuid> = sqlx::query_scalar(
        "SELECT warehouse_id FROM tasks WHERE related_order_id = $1 ORDER BY created_at ASC LIMIT 1"
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten();

    Ok(Json(MerchantOrderWithItems {
        order,
        items,
        allocated_warehouse_id,
    }))
}

async fn merchant_create_order(
    State(state): State<AppState>,
    user: AuthUser,
    Json(payload): Json<CreateMerchantOrderRequest>,
) -> ApiResult<MerchantOrderWithItems> {
    let merchant_id = require_merchant_id(&user)?;

    if payload.customer.trim().is_empty() {
        return Err(ApiError::BadRequest("customer gerekli"));
    }
    if payload.items.is_empty() {
        return Err(ApiError::BadRequest("items gerekli"));
    }
    if payload.items.iter().any(|i| i.quantity <= 0) {
        return Err(ApiError::BadRequest("quantity > 0 olmalı"));
    }

    let product_ids: Vec<i32> = payload.items.iter().map(|i| i.product_id).collect();

    let products = sqlx::query_as::<_, MerchantProduct>(
        r#"
        SELECT id, merchant_id, name, sku, price_cents, currency, created_at
        FROM products
        WHERE tenant_id = $1 AND merchant_id = $2 AND id = ANY($3)
        "#
    )
    .bind(user.tenant_id)
    .bind(merchant_id)
    .bind(&product_ids)
    .fetch_all(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Ürünler alınamadı: {}", e)))?;

    if products.len() != product_ids.len() {
        return Err(ApiError::BadRequest("Ürün(ler) merchant'a ait değil"));
    }

    // Choose a single warehouse that can fulfill all items
    let warehouse_ids = sqlx::query_scalar::<_, Uuid>(
        r#"
        SELECT DISTINCT warehouse_id
        FROM inventory
        WHERE tenant_id = $1 AND merchant_id = $2
        "#
    )
    .bind(user.tenant_id)
    .bind(merchant_id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Warehouse bulunamadı: {}", e)))?;

    let mut chosen: Option<Uuid> = None;
    'outer: for wid in warehouse_ids {
        for item in &payload.items {
            let inv = sqlx::query_as::<_, InventoryRow>(
                r#"
                SELECT id, warehouse_id, merchant_id, product_id, on_hand, reserved, updated_at
                FROM inventory
                WHERE tenant_id = $1 AND merchant_id = $2 AND warehouse_id = $3 AND product_id = $4
                "#
            )
            .bind(user.tenant_id)
            .bind(merchant_id)
            .bind(wid)
            .bind(item.product_id)
            .fetch_optional(&state.db)
            .await
            .map_err(|e| ApiError::Internal(format!("Inventory okunamadı: {}", e)))?;

            let Some(inv) = inv else { continue 'outer; };
            let available = inv.on_hand - inv.reserved;
            if available < item.quantity {
                continue 'outer;
            }
        }
        chosen = Some(wid);
        break;
    }

    let warehouse_id = chosen.ok_or(ApiError::BadRequest("Yeterli stok yok"))?;

    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|e| ApiError::Internal(format!("Tx açılamadı: {}", e)))?;

    let channel = payload.channel.unwrap_or_else(|| "MANUAL".to_string());
    let order = sqlx::query_as::<_, MerchantOrder>(
        r#"
        INSERT INTO orders (tenant_id, merchant_id, customer, quantity, status, channel, external_order_ref, ship_to)
        VALUES ($1,$2,$3,0,'PENDING',$4::order_channel,$5,$6)
        RETURNING id, merchant_id, customer, status, channel::text as channel, external_order_ref, ship_to, created_at
        "#
    )
    .bind(user.tenant_id)
    .bind(merchant_id)
    .bind(payload.customer)
    .bind(channel)
    .bind(payload.external_order_ref)
    .bind(payload.ship_to)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| ApiError::Internal(format!("Sipariş oluşturulamadı: {}", e)))?;

    let mut created_items: Vec<OrderItemRow> = Vec::new();
    for item in &payload.items {
        let p = products.iter().find(|p| p.id == item.product_id).unwrap();

        let row = sqlx::query_as::<_, OrderItemRow>(
            r#"
            INSERT INTO order_items (tenant_id, order_id, product_id, sku_snapshot, name_snapshot, quantity, unit_price_cents, currency)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
            RETURNING id, order_id, product_id, sku_snapshot, name_snapshot, quantity, unit_price_cents, currency, created_at
            "#
        )
        .bind(user.tenant_id)
        .bind(order.id)
        .bind(item.product_id)
        .bind(p.sku.clone())
        .bind(p.name.clone())
        .bind(item.quantity)
        .bind(p.price_cents)
        .bind(p.currency.clone())
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| ApiError::Internal(format!("Order item eklenemedi: {}", e)))?;

        created_items.push(row);

        sqlx::query(
            r#"
            UPDATE inventory
            SET reserved = reserved + $1, updated_at = now()
            WHERE tenant_id = $2 AND merchant_id = $3 AND warehouse_id = $4 AND product_id = $5
            "#
        )
        .bind(item.quantity)
        .bind(user.tenant_id)
        .bind(merchant_id)
        .bind(warehouse_id)
        .bind(item.product_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| ApiError::Internal(format!("Stok reserve edilemedi: {}", e)))?;

        sqlx::query(
            r#"
            INSERT INTO inventory_movements (tenant_id, warehouse_id, merchant_id, product_id, movement_type, quantity_delta, ref_type, ref_id, created_by)
            VALUES ($1,$2,$3,$4,'RESERVE',$5,'ORDER',$6,$7)
            "#
        )
        .bind(user.tenant_id)
        .bind(warehouse_id)
        .bind(merchant_id)
        .bind(item.product_id)
        .bind(-item.quantity)
        .bind(order.id.to_string())
        .bind(user.user_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| ApiError::Internal(format!("Movement yazılamadı: {}", e)))?;
    }

    let payload_json = json!({"order_id": order.id, "merchant_id": merchant_id});
    sqlx::query(
         r#"
         INSERT INTO tasks (tenant_id, warehouse_id, task_type, status, priority, related_order_id, payload)
         VALUES ($1,$2,'PICK','OPEN',2,$3,$4),
             ($1,$2,'PACK','OPEN',3,$3,$4)
         "#
    )
    .bind(user.tenant_id)
    .bind(warehouse_id)
    .bind(order.id)
    .bind(payload_json)
    .execute(&mut *tx)
    .await
    .map_err(|e| ApiError::Internal(format!("Task oluşturulamadı: {}", e)))?;

    tx.commit()
        .await
        .map_err(|e| ApiError::Internal(format!("Commit başarısız: {}", e)))?;

    audit_log(
        &state.db,
        user.tenant_id,
        user.user_id,
        &user.role,
        "MERCHANT",
        Some(merchant_id.to_string()),
        "CREATE_ORDER",
        "order",
        Some(order.id.to_string()),
        None,
        Some(json!({"warehouse_id": warehouse_id})),
    )
    .await;

    Ok(Json(MerchantOrderWithItems {
        order,
        items: created_items,
        allocated_warehouse_id: Some(warehouse_id),
    }))
}

// --- WAREHOUSE ---

async fn warehouse_list_tasks(
    State(state): State<AppState>,
    user: AuthUser,
    Path(warehouse_id): Path<Uuid>,
) -> ApiResult<Vec<TaskRow>> {
    require_warehouse_scope(&user, warehouse_id)?;

    let rows = if user.role == "WO" {
        sqlx::query_as::<_, TaskRow>(
            r#"
            SELECT id, warehouse_id, task_type::text as task_type, status::text as status, priority, assigned_to, related_order_id, payload, created_at, completed_at
            FROM tasks
            WHERE tenant_id = $1 AND warehouse_id = $2 AND assigned_to = $3
            ORDER BY created_at DESC
            "#
        )
        .bind(user.tenant_id)
        .bind(warehouse_id)
        .bind(user.user_id)
        .fetch_all(&state.db)
        .await
    } else {
        sqlx::query_as::<_, TaskRow>(
            r#"
            SELECT id, warehouse_id, task_type::text as task_type, status::text as status, priority, assigned_to, related_order_id, payload, created_at, completed_at
            FROM tasks
            WHERE tenant_id = $1 AND warehouse_id = $2
            ORDER BY created_at DESC
            "#
        )
        .bind(user.tenant_id)
        .bind(warehouse_id)
        .fetch_all(&state.db)
        .await
    }
    .map_err(|e| ApiError::Internal(format!("Tasks alınamadı: {}", e)))?;

    Ok(Json(rows))
}

async fn warehouse_assign_task(
    State(state): State<AppState>,
    user: AuthUser,
    Path((warehouse_id, task_id, user_id)): Path<(Uuid, Uuid, Uuid)>,
) -> ApiResult<serde_json::Value> {
    require_warehouse_scope(&user, warehouse_id)?;
    ensure_role(&user, &["WM", "SUPERADMIN"])?;

    let res = sqlx::query(
        r#"
        UPDATE tasks
        SET assigned_to = $1, status = 'ASSIGNED'
        WHERE tenant_id = $2 AND warehouse_id = $3 AND id = $4
        "#
    )
    .bind(user_id)
    .bind(user.tenant_id)
    .bind(warehouse_id)
    .bind(task_id)
    .execute(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Task atanamadı: {}", e)))?;

    if res.rows_affected() == 0 {
        return Err(ApiError::NotFound("Task bulunamadı"));
    }

    audit_log(
        &state.db,
        user.tenant_id,
        user.user_id,
        &user.role,
        "WAREHOUSE",
        Some(warehouse_id.to_string()),
        "ASSIGN_TASK",
        "task",
        Some(task_id.to_string()),
        None,
        Some(json!({"assigned_to": user_id})),
    )
    .await;

    Ok(Json(json!({"ok": true})))
}

async fn warehouse_complete_task(
    State(state): State<AppState>,
    user: AuthUser,
    Path((warehouse_id, task_id)): Path<(Uuid, Uuid)>,
) -> ApiResult<serde_json::Value> {
    require_warehouse_scope(&user, warehouse_id)?;

    if user.role == "WO" {
        let assigned: Option<Uuid> = sqlx::query_scalar(
            "SELECT assigned_to FROM tasks WHERE tenant_id = $1 AND warehouse_id = $2 AND id = $3"
        )
        .bind(user.tenant_id)
        .bind(warehouse_id)
        .bind(task_id)
        .fetch_optional(&state.db)
        .await
        .map_err(|e| ApiError::Internal(format!("Task okunamadı: {}", e)))?;

        if assigned != Some(user.user_id) {
            return Err(ApiError::Forbidden("Task size atanmadı"));
        }
    }

    let res = sqlx::query(
        r#"
        UPDATE tasks
        SET status = 'DONE', completed_at = now()
        WHERE tenant_id = $1 AND warehouse_id = $2 AND id = $3
        "#
    )
    .bind(user.tenant_id)
    .bind(warehouse_id)
    .bind(task_id)
    .execute(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Task tamamlanamadı: {}", e)))?;

    if res.rows_affected() == 0 {
        return Err(ApiError::NotFound("Task bulunamadı"));
    }

    audit_log(
        &state.db,
        user.tenant_id,
        user.user_id,
        &user.role,
        "WAREHOUSE",
        Some(warehouse_id.to_string()),
        "COMPLETE_TASK",
        "task",
        Some(task_id.to_string()),
        None,
        None,
    )
    .await;

    Ok(Json(json!({"ok": true})))
}

async fn warehouse_inventory_adjust(
    State(state): State<AppState>,
    user: AuthUser,
    Path(warehouse_id): Path<Uuid>,
    Json(payload): Json<CreateInventoryAdjustment>,
) -> ApiResult<serde_json::Value> {
    require_warehouse_scope(&user, warehouse_id)?;
    ensure_role(&user, &["WM", "WO", "SUPERADMIN"])?;
    if payload.quantity_delta == 0 {
        return Err(ApiError::BadRequest("quantity_delta != 0"));
    }

    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|e| ApiError::Internal(format!("Tx açılamadı: {}", e)))?;

    sqlx::query(
        r#"
        INSERT INTO inventory (tenant_id, warehouse_id, merchant_id, product_id, on_hand, reserved)
        VALUES ($1,$2,$3,$4,GREATEST($5,0),0)
        ON CONFLICT (warehouse_id, product_id) DO UPDATE
        SET on_hand = GREATEST(inventory.on_hand + EXCLUDED.on_hand, 0),
            updated_at = now()
        "#
    )
    .bind(user.tenant_id)
    .bind(warehouse_id)
    .bind(payload.merchant_id)
    .bind(payload.product_id)
    .bind(payload.quantity_delta)
    .execute(&mut *tx)
    .await
    .map_err(|e| ApiError::Internal(format!("Inventory güncellenemedi: {}", e)))?;

    sqlx::query(
        "INSERT INTO inventory_movements (tenant_id, warehouse_id, merchant_id, product_id, movement_type, quantity_delta, ref_type, notes, created_by)\
         VALUES ($1,$2,$3,$4,'ADJUST',$5,'MANUAL',$6,$7)"
    )
    .bind(user.tenant_id)
    .bind(warehouse_id)
    .bind(payload.merchant_id)
    .bind(payload.product_id)
    .bind(payload.quantity_delta)
    .bind(payload.notes)
    .bind(user.user_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| ApiError::Internal(format!("Movement yazılamadı: {}", e)))?;

    tx.commit()
        .await
        .map_err(|e| ApiError::Internal(format!("Commit başarısız: {}", e)))?;

    Ok(Json(json!({"ok": true})))
}

// --- ADMIN ---

async fn admin_list_warehouses(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Vec<WarehouseRow>> {
    ensure_role(&user, &["SUPERADMIN"])?;

    let rows = sqlx::query_as::<_, WarehouseRow>(
        r#"
SELECT id, tenant_id, name,
       code, address_line_1, address_line_2, city, region, country, postal_code,
       lat, lng, area_m2, workers_count, cold_chain_supported,
       metadata,
       created_at, updated_at
FROM warehouses
WHERE tenant_id = $1
ORDER BY created_at DESC
"#
    )
    .bind(user.tenant_id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Warehouses alınamadı: {}", e)))?;

    Ok(Json(rows))
}

async fn admin_create_warehouse(
    State(state): State<AppState>,
    user: AuthUser,
    Json(payload): Json<CreateWarehouseRequest>,
) -> ApiResult<WarehouseRow> {
    ensure_role(&user, &["SUPERADMIN"])?;
    if payload.name.trim().is_empty() {
        return Err(ApiError::BadRequest("name gerekli"));
    }

    let created = sqlx::query_as::<_, WarehouseRow>(
        r#"
INSERT INTO warehouses (
    tenant_id, name,
    code, address_line_1, address_line_2, city, region, country, postal_code,
    lat, lng, area_m2, workers_count, cold_chain_supported,
    metadata
)
VALUES (
    $1, $2,
    $3, $4, $5, $6, $7, $8, $9,
    $10, $11, $12, $13, $14,
    $15
)
RETURNING id, tenant_id, name,
          code, address_line_1, address_line_2, city, region, country, postal_code,
          lat, lng, area_m2, workers_count, cold_chain_supported,
          metadata,
          created_at, updated_at
"#
    )
    .bind(user.tenant_id)
    .bind(payload.name)
    .bind(payload.code)
    .bind(payload.address_line_1)
    .bind(payload.address_line_2)
    .bind(payload.city)
    .bind(payload.region)
    .bind(payload.country)
    .bind(payload.postal_code)
    .bind(payload.lat)
    .bind(payload.lng)
    .bind(payload.area_m2)
    .bind(payload.workers_count)
    .bind(payload.cold_chain_supported.unwrap_or(false))
    .bind(payload.metadata.unwrap_or_else(|| json!({})))
    .fetch_one(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Warehouse oluşturulamadı: {}", e)))?;

    audit_log(
        &state.db,
        user.tenant_id,
        user.user_id,
        &user.role,
        "SYSTEM",
        None,
        "CREATE_WAREHOUSE",
        "warehouse",
        Some(created.id.to_string()),
        None,
        Some(json!({
            "name": created.name,
            "code": created.code,
            "city": created.city,
            "country": created.country,
        })),
    )
    .await;

    Ok(Json(created))
}

async fn admin_delete_warehouse(
    State(state): State<AppState>,
    user: AuthUser,
    Path(warehouse_id): Path<Uuid>,
) -> ApiResult<serde_json::Value> {
    ensure_role(&user, &["SUPERADMIN"])?;

    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|e| ApiError::Internal(format!("Tx açılamadı: {}", e)))?;

    // Force logout for users currently scoped to this warehouse.
    sqlx::query(
        r#"
DELETE FROM refresh_tokens rt
USING users u
WHERE rt.user_id = u.id
  AND u.tenant_id = $1
  AND u.warehouse_id = $2
"#,
    )
    .bind(user.tenant_id)
    .bind(warehouse_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| ApiError::Internal(format!("Refresh tokenlar silinemedi: {}", e)))?;

    // Delete warehouse (will cascade to warehouse_staff/inventory/tasks/shipments/etc).
    let deleted: Option<Uuid> = sqlx::query_scalar(
        "DELETE FROM warehouses WHERE tenant_id = $1 AND id = $2 RETURNING id",
    )
    .bind(user.tenant_id)
    .bind(warehouse_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| ApiError::Internal(format!("Warehouse silinemedi: {}", e)))?;

    if deleted.is_none() {
        return Err(ApiError::NotFound("Warehouse bulunamadı"));
    }

    tx.commit()
        .await
        .map_err(|e| ApiError::Internal(format!("Commit başarısız: {}", e)))?;

    audit_log(
        &state.db,
        user.tenant_id,
        user.user_id,
        &user.role,
        "SYSTEM",
        None,
        "DELETE_WAREHOUSE",
        "warehouse",
        Some(warehouse_id.to_string()),
        None,
        None,
    )
    .await;

    Ok(Json(json!({"ok": true})))
}

async fn admin_list_warehouse_staff(
    State(state): State<AppState>,
    user: AuthUser,
    Path(warehouse_id): Path<Uuid>,
) -> ApiResult<Vec<WarehouseStaffRow>> {
    ensure_role(&user, &["SUPERADMIN"])?;

    // Ensure warehouse belongs to tenant
    let exists: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM warehouses WHERE tenant_id = $1 AND id = $2",
    )
    .bind(user.tenant_id)
    .bind(warehouse_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Warehouse okunamadı: {}", e)))?;

    if exists.is_none() {
        return Err(ApiError::NotFound("Warehouse bulunamadı"));
    }

    let rows = sqlx::query_as::<_, WarehouseStaffRow>(
        r#"
SELECT ws.user_id,
       u.email,
       u.role::TEXT as role,
       ws.warehouse_id,
       ws.job_title,
       ws.active,
       ws.created_at
FROM warehouse_staff ws
JOIN users u ON u.id = ws.user_id
WHERE ws.tenant_id = $1 AND ws.warehouse_id = $2
ORDER BY ws.created_at DESC
"#,
    )
    .bind(user.tenant_id)
    .bind(warehouse_id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Warehouse staff alınamadı: {}", e)))?;

    Ok(Json(rows))
}

async fn admin_create_warehouse_staff(
    State(state): State<AppState>,
    user: AuthUser,
    Path(warehouse_id): Path<Uuid>,
    Json(payload): Json<AdminCreateWarehouseStaff>,
) -> ApiResult<PublicUser> {
    ensure_role(&user, &["SUPERADMIN"])?;

    let email = payload.email.to_lowercase();
    if !email.contains('@') {
        return Err(ApiError::BadRequest("Geçersiz email"));
    }
    if payload.password.len() < 6 {
        return Err(ApiError::BadRequest("Şifre en az 6 karakter olmalı"));
    }

    let role = normalize_role(Some(payload.role))?;
    if role != "WM" && role != "WO" {
        return Err(ApiError::BadRequest("Role sadece WM veya WO olabilir"));
    }

    // Ensure warehouse belongs to tenant
    let exists: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM warehouses WHERE tenant_id = $1 AND id = $2",
    )
    .bind(user.tenant_id)
    .bind(warehouse_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Warehouse okunamadı: {}", e)))?;

    if exists.is_none() {
        return Err(ApiError::NotFound("Warehouse bulunamadı"));
    }

    let password_hash = hash(&payload.password, 12)
        .map_err(|e| ApiError::Internal(format!("Şifre hashlenemedi: {}", e)))?;

    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|e| ApiError::Internal(format!("Tx açılamadı: {}", e)))?;

    let created_user = sqlx::query_as::<_, User>(
        "INSERT INTO users (tenant_id, email, password_hash, role, warehouse_id)\
         VALUES ($1, $2, $3, $4::user_role, $5)\
         RETURNING id, tenant_id, email, password_hash, role::TEXT as role, warehouse_id, merchant_id, created_at",
    )
    .bind(user.tenant_id)
    .bind(email)
    .bind(password_hash)
    .bind(role.clone())
    .bind(warehouse_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| {
        if let Some(db_err) = e.as_database_error() {
            if db_err.message().contains("users_email_key") || db_err.message().contains("already exists") {
                return ApiError::Conflict("Email zaten kayıtlı");
            }
        }
        ApiError::Internal(format!("Staff kullanıcı oluşturulamadı: {}", e))
    })?;

    sqlx::query(
        r#"
INSERT INTO warehouse_staff (tenant_id, warehouse_id, user_id, job_title, active)
VALUES ($1, $2, $3, $4, TRUE)
ON CONFLICT (warehouse_id, user_id) DO UPDATE
SET job_title = EXCLUDED.job_title, active = TRUE
"#,
    )
    .bind(user.tenant_id)
    .bind(warehouse_id)
    .bind(created_user.id)
    .bind(payload.job_title)
    .execute(&mut *tx)
    .await
    .map_err(|e| ApiError::Internal(format!("warehouse_staff yazılamadı: {}", e)))?;

    tx.commit()
        .await
        .map_err(|e| ApiError::Internal(format!("Commit başarısız: {}", e)))?;

    audit_log(
        &state.db,
        user.tenant_id,
        user.user_id,
        &user.role,
        "WAREHOUSE",
        Some(warehouse_id.to_string()),
        "CREATE_WAREHOUSE_STAFF",
        "user",
        Some(created_user.id.to_string()),
        None,
        Some(json!({
            "email": created_user.email,
            "role": created_user.role,
            "warehouse_id": warehouse_id
        })),
    )
    .await;

    Ok(Json(to_public_user(&created_user)))
}

async fn admin_update_warehouse_staff(
    State(state): State<AppState>,
    user: AuthUser,
    Path((warehouse_id, user_id)): Path<(Uuid, Uuid)>,
    Json(payload): Json<AdminUpdateWarehouseStaff>,
) -> ApiResult<serde_json::Value> {
    ensure_role(&user, &["SUPERADMIN"])?;

    // Ensure warehouse belongs to tenant
    let wh_exists: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM warehouses WHERE tenant_id = $1 AND id = $2",
    )
    .bind(user.tenant_id)
    .bind(warehouse_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Warehouse okunamadı: {}", e)))?;

    if wh_exists.is_none() {
        return Err(ApiError::NotFound("Warehouse bulunamadı"));
    }

    // Ensure the staff mapping exists
    let staff_exists: Option<Uuid> = sqlx::query_scalar(
        "SELECT user_id FROM warehouse_staff WHERE tenant_id = $1 AND warehouse_id = $2 AND user_id = $3",
    )
    .bind(user.tenant_id)
    .bind(warehouse_id)
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Warehouse staff okunamadı: {}", e)))?;

    if staff_exists.is_none() {
        return Err(ApiError::NotFound("Warehouse staff bulunamadı"));
    }

    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|e| ApiError::Internal(format!("Tx açılamadı: {}", e)))?;

    // Update staff active/job_title
    sqlx::query(
        "UPDATE warehouse_staff SET active = $1, job_title = $2 WHERE tenant_id = $3 AND warehouse_id = $4 AND user_id = $5",
    )
    .bind(payload.active)
    .bind(payload.job_title.clone())
    .bind(user.tenant_id)
    .bind(warehouse_id)
    .bind(user_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| ApiError::Internal(format!("Warehouse staff güncellenemedi: {}", e)))?;

    if payload.active {
        // Reactivate: ensure users.warehouse_id is set
        sqlx::query("UPDATE users SET warehouse_id = $1 WHERE tenant_id = $2 AND id = $3")
            .bind(warehouse_id)
            .bind(user.tenant_id)
            .bind(user_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| ApiError::Internal(format!("User warehouse_id güncellenemedi: {}", e)))?;
    } else {
        // Deactivate: remove warehouse scope and force logout
        sqlx::query("UPDATE users SET warehouse_id = NULL WHERE tenant_id = $1 AND id = $2")
            .bind(user.tenant_id)
            .bind(user_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| ApiError::Internal(format!("User scope kaldırılamadı: {}", e)))?;

        sqlx::query("DELETE FROM refresh_tokens WHERE user_id = $1")
            .bind(user_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| ApiError::Internal(format!("Refresh tokenlar silinemedi: {}", e)))?;
    }

    tx.commit()
        .await
        .map_err(|e| ApiError::Internal(format!("Commit başarısız: {}", e)))?;

    audit_log(
        &state.db,
        user.tenant_id,
        user.user_id,
        &user.role,
        "WAREHOUSE",
        Some(warehouse_id.to_string()),
        if payload.active { "ACTIVATE_WAREHOUSE_STAFF" } else { "DEACTIVATE_WAREHOUSE_STAFF" },
        "user",
        Some(user_id.to_string()),
        None,
        Some(json!({
            "warehouse_id": warehouse_id,
            "user_id": user_id,
            "active": payload.active,
            "job_title": payload.job_title,
        })),
    )
    .await;

    Ok(Json(json!({"ok": true})))
}

async fn admin_reset_warehouse_staff_password(
    State(state): State<AppState>,
    user: AuthUser,
    Path((warehouse_id, user_id)): Path<(Uuid, Uuid)>,
    Json(payload): Json<AdminResetWarehouseStaffPassword>,
) -> ApiResult<serde_json::Value> {
    ensure_role(&user, &["SUPERADMIN"])?;

    if payload.password.len() < 6 {
        return Err(ApiError::BadRequest("Şifre en az 6 karakter olmalı"));
    }

    // Ensure staff mapping exists for this warehouse
    let staff_exists: Option<Uuid> = sqlx::query_scalar(
        "SELECT user_id FROM warehouse_staff WHERE tenant_id = $1 AND warehouse_id = $2 AND user_id = $3",
    )
    .bind(user.tenant_id)
    .bind(warehouse_id)
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Warehouse staff okunamadı: {}", e)))?;

    if staff_exists.is_none() {
        return Err(ApiError::NotFound("Warehouse staff bulunamadı"));
    }

    let password_hash = hash(&payload.password, 12)
        .map_err(|e| ApiError::Internal(format!("Şifre hashlenemedi: {}", e)))?;

    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|e| ApiError::Internal(format!("Tx açılamadı: {}", e)))?;

    sqlx::query("UPDATE users SET password_hash = $1 WHERE tenant_id = $2 AND id = $3")
        .bind(password_hash)
        .bind(user.tenant_id)
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| ApiError::Internal(format!("Şifre güncellenemedi: {}", e)))?;

    // Force re-login
    sqlx::query("DELETE FROM refresh_tokens WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| ApiError::Internal(format!("Refresh tokenlar silinemedi: {}", e)))?;

    tx.commit()
        .await
        .map_err(|e| ApiError::Internal(format!("Commit başarısız: {}", e)))?;

    audit_log(
        &state.db,
        user.tenant_id,
        user.user_id,
        &user.role,
        "WAREHOUSE",
        Some(warehouse_id.to_string()),
        "RESET_WAREHOUSE_STAFF_PASSWORD",
        "user",
        Some(user_id.to_string()),
        None,
        Some(json!({"warehouse_id": warehouse_id, "user_id": user_id})),
    )
    .await;

    Ok(Json(json!({"ok": true})))
}

async fn admin_get_home_content(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<serde_json::Value> {
    ensure_role(&user, &["SUPERADMIN"])?;

    let row = sqlx::query_as::<_, PublicHomeContentRow>(
        r#"
SELECT tenant_id, content, created_at, updated_at
FROM public_home_content
WHERE tenant_id = $1
"#,
    )
    .bind(user.tenant_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Home content alınamadı: {}", e)))?;

    Ok(Json(row.map(|r| r.content).unwrap_or_else(|| json!({}))))
}

async fn admin_upsert_home_content(
    State(state): State<AppState>,
    user: AuthUser,
    Json(payload): Json<AdminUpsertHomeContent>,
) -> ApiResult<serde_json::Value> {
    ensure_role(&user, &["SUPERADMIN"])?;

    let row = sqlx::query_as::<_, PublicHomeContentRow>(
        r#"
INSERT INTO public_home_content (tenant_id, content)
VALUES ($1, $2)
ON CONFLICT (tenant_id) DO UPDATE
SET content = EXCLUDED.content,
    updated_at = now()
RETURNING tenant_id, content, created_at, updated_at
"#,
    )
    .bind(user.tenant_id)
    .bind(payload.content)
    .fetch_one(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Home content kaydedilemedi: {}", e)))?;

    audit_log(
        &state.db,
        user.tenant_id,
        user.user_id,
        &user.role,
        "SYSTEM",
        None,
        "UPSERT_HOME_CONTENT",
        "public_home_content",
        Some(user.tenant_id.to_string()),
        None,
        Some(row.content.clone()),
    )
    .await;

    Ok(Json(row.content))
}

async fn admin_list_public_locations(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Vec<PublicLocationRow>> {
    ensure_role(&user, &["SUPERADMIN"])?;

    let rows = sqlx::query_as::<_, PublicLocationRow>(
        r#"
SELECT id, tenant_id, name, city, region, country, lat, lng, is_active, sort_order, created_at, updated_at
FROM public_locations
WHERE tenant_id = $1
ORDER BY sort_order ASC, city ASC
"#
    )
    .bind(user.tenant_id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Public locations alınamadı: {}", e)))?;

    Ok(Json(rows))
}

async fn admin_create_public_location(
    State(state): State<AppState>,
    user: AuthUser,
    Json(payload): Json<AdminCreatePublicLocation>,
) -> ApiResult<PublicLocationRow> {
    ensure_role(&user, &["SUPERADMIN"])?;
    if payload.name.trim().is_empty() {
        return Err(ApiError::BadRequest("name gerekli"));
    }
    if payload.city.trim().is_empty() {
        return Err(ApiError::BadRequest("city gerekli"));
    }

    let created = sqlx::query_as::<_, PublicLocationRow>(
        r#"
INSERT INTO public_locations (tenant_id, name, city, region, country, lat, lng, is_active, sort_order)
VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
RETURNING id, tenant_id, name, city, region, country, lat, lng, is_active, sort_order, created_at, updated_at
"#
    )
    .bind(user.tenant_id)
    .bind(payload.name)
    .bind(payload.city)
    .bind(payload.region)
    .bind(payload.country.unwrap_or_else(|| "USA".to_string()))
    .bind(payload.lat)
    .bind(payload.lng)
    .bind(payload.is_active.unwrap_or(true))
    .bind(payload.sort_order.unwrap_or(0))
    .fetch_one(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Public location oluşturulamadı: {}", e)))?;

    audit_log(
        &state.db,
        user.tenant_id,
        user.user_id,
        &user.role,
        "SYSTEM",
        None,
        "CREATE_PUBLIC_LOCATION",
        "public_location",
        Some(created.id.to_string()),
        None,
        Some(json!({"name": created.name, "city": created.city})),
    )
    .await;

    Ok(Json(created))
}

async fn admin_update_public_location(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(payload): Json<AdminUpdatePublicLocation>,
) -> ApiResult<PublicLocationRow> {
    ensure_role(&user, &["SUPERADMIN"])?;

    let updated = sqlx::query_as::<_, PublicLocationRow>(
        r#"
UPDATE public_locations
SET name = COALESCE($1, name),
    city = COALESCE($2, city),
    region = COALESCE($3, region),
    country = COALESCE($4, country),
    lat = COALESCE($5, lat),
    lng = COALESCE($6, lng),
    is_active = COALESCE($7, is_active),
    sort_order = COALESCE($8, sort_order),
    updated_at = now()
WHERE tenant_id = $9 AND id = $10
RETURNING id, tenant_id, name, city, region, country, lat, lng, is_active, sort_order, created_at, updated_at
"#
    )
    .bind(payload.name)
    .bind(payload.city)
    .bind(payload.region)
    .bind(payload.country)
    .bind(payload.lat)
    .bind(payload.lng)
    .bind(payload.is_active)
    .bind(payload.sort_order)
    .bind(user.tenant_id)
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Public location güncellenemedi: {}", e)))?
    .ok_or(ApiError::NotFound("Public location bulunamadı"))?;

    audit_log(
        &state.db,
        user.tenant_id,
        user.user_id,
        &user.role,
        "SYSTEM",
        None,
        "UPDATE_PUBLIC_LOCATION",
        "public_location",
        Some(updated.id.to_string()),
        None,
        Some(json!({"name": updated.name, "city": updated.city, "is_active": updated.is_active})),
    )
    .await;

    Ok(Json(updated))
}

async fn admin_delete_public_location(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<serde_json::Value> {
    ensure_role(&user, &["SUPERADMIN"])?;

    let res = sqlx::query(
        "DELETE FROM public_locations WHERE tenant_id = $1 AND id = $2"
    )
    .bind(user.tenant_id)
    .bind(id)
    .execute(&state.db)
    .await
    .map_err(|e| ApiError::Internal(format!("Public location silinemedi: {}", e)))?;

    if res.rows_affected() == 0 {
        return Err(ApiError::NotFound("Public location bulunamadı"));
    }

    audit_log(
        &state.db,
        user.tenant_id,
        user.user_id,
        &user.role,
        "SYSTEM",
        None,
        "DELETE_PUBLIC_LOCATION",
        "public_location",
        Some(id.to_string()),
        None,
        None,
    )
    .await;

    Ok(Json(json!({"ok": true})))
}
