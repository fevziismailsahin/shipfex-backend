use axum::{
    routing::{get, post, delete, patch},
    Router,
    Json,
    extract::{State, Path},
    http::Method,
};
use serde::{Deserialize, Serialize};
use sqlx::{postgres::PgPoolOptions, PgPool, FromRow};
use std::net::SocketAddr;
use tower_http::cors::{Any, CorsLayer};

// --- Veri Modelleri ---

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

#[derive(Clone)]
struct AppState {
    db: PgPool,
}

#[tokio::main]
async fn main() {
    // 1. Logları başlat
    tracing_subscriber::fmt::init();
    dotenvy::dotenv().ok();

    // 2. Veritabanı Bağlantısı
    let db_url = std::env::var("DATABASE_URL").expect("DATABASE_URL yok! .env dosyasını kontrol et.");
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&db_url)
        .await
        .expect("DB Bağlantı Hatası: Docker çalışıyor mu?");

    println!(">> ✅ Veritabanı Bağlı!");

    // 3. Tabloları Oluştur (Yoksa)
    // Ürünler Tablosu
    sqlx::query(r#"
        CREATE TABLE IF NOT EXISTS products (
            id SERIAL PRIMARY KEY,
            name TEXT NOT NULL,
            sku TEXT UNIQUE NOT NULL,
            stock INT NOT NULL DEFAULT 0
        );
    "#).execute(&pool).await.expect("Ürün tablosu hatası");

    // Siparişler Tablosu
    sqlx::query(r#"
        CREATE TABLE IF NOT EXISTS orders (
            id SERIAL PRIMARY KEY,
            product_id INT REFERENCES products(id),
            customer TEXT NOT NULL,
            quantity INT NOT NULL,
            status TEXT NOT NULL DEFAULT 'Hazırlanıyor'
        );
    "#).execute(&pool).await.expect("Sipariş tablosu hatası");
    
    let state = AppState { db: pool };

    // 4. CORS (Güvenlik) Ayarları
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([Method::GET, Method::POST, Method::DELETE, Method::PATCH])
        .allow_headers(Any);

    // 5. Rotalar
    let app = Router::new()
        .route("/", get(health_check))
        // Ürün Rotaları
        .route("/products", get(list_products))
        .route("/products", post(add_product))
        .route("/products/{id}", delete(delete_product))      // Ürünü siler (Siparişleriyle beraber)
        .route("/products/{id}/stock", patch(update_stock))   // Stok günceller
        // Sipariş Rotaları
        .route("/orders", post(create_order))                 // Sipariş oluşturur (Stok düşer)
        .route("/orders", get(list_orders))                   // Siparişleri listeler
        .route("/orders/{id}", delete(delete_order))          // Siparişi iptal eder (Stok iade eder)
        .layer(cors)
        .with_state(state);

    // 6. Başlat
    let addr = SocketAddr::from(([127, 0, 0, 1], 3000));
    println!(">> Shipfex Lojistik Sistemi Hazır: http://{}", addr);
    
    let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
    axum::serve(listener, app).await.unwrap();
}

async fn health_check() -> &'static str { "Shipfex Online 🟢" }

// --- ÜRÜN İŞLEMLERİ ---

async fn list_products(State(state): State<AppState>) -> Json<Vec<Product>> {
    let products = sqlx::query_as::<_, Product>("SELECT * FROM products ORDER BY id DESC")
        .fetch_all(&state.db).await.unwrap_or_else(|_| vec![]);
    Json(products)
}

async fn add_product(State(state): State<AppState>, Json(payload): Json<CreateProduct>) -> Json<Product> {
    let product = sqlx::query_as::<_, Product>("INSERT INTO products (name, sku, stock) VALUES ($1, $2, $3) RETURNING *")
        .bind(payload.name).bind(payload.sku).bind(payload.stock)
        .fetch_one(&state.db).await.expect("Ekleme hatası: Aynı SKU olabilir");
    Json(product)
}

// Ürün Silme (Cascade Delete - Bağlı siparişleri de temizler)
async fn delete_product(
    State(state): State<AppState>,
    Path(id): Path<i32>,
) -> Result<Json<String>, String> {
    
    // Önce bu ürüne ait siparişleri temizle
    sqlx::query("DELETE FROM orders WHERE product_id = $1")
        .bind(id)
        .execute(&state.db)
        .await
        .map_err(|e| format!("Sipariş temizleme hatası: {}", e))?;

    // Sonra ürünü sil
    let result = sqlx::query("DELETE FROM products WHERE id = $1")
        .bind(id)
        .execute(&state.db)
        .await
        .map_err(|e| format!("Ürün silme hatası: {}", e))?;
    
    if result.rows_affected() == 0 {
        return Err("Silinecek ürün bulunamadı".to_string());
    }

    Ok(Json("Ürün ve geçmiş siparişleri başarıyla silindi.".to_string()))
}

// Stok Güncelleme (Negatif Stok Korumalı)
async fn update_stock(
    State(state): State<AppState>,
    Path(id): Path<i32>,
    Json(payload): Json<UpdateStock>,
) -> Result<Json<Product>, String> {
    
    // Mevcut stogu kontrol et
    let product: Product = sqlx::query_as("SELECT * FROM products WHERE id = $1")
        .bind(id)
        .fetch_one(&state.db)
        .await
        .map_err(|_| "Ürün bulunamadı")?;

    if product.stock + payload.amount < 0 {
        return Err("Stok 0'dan aşağı düşemez!".to_string());
    }

    let updated_product = sqlx::query_as::<_, Product>(
        "UPDATE products SET stock = stock + $1 WHERE id = $2 RETURNING *"
    )
    .bind(payload.amount)
    .bind(id)
    .fetch_one(&state.db)
    .await
    .map_err(|_| "Güncelleme hatası")?;

    Ok(Json(updated_product))
}

// --- SİPARİŞ İŞLEMLERİ ---

async fn list_orders(State(state): State<AppState>) -> Json<Vec<Order>> {
    let orders = sqlx::query_as::<_, Order>("SELECT * FROM orders ORDER BY id DESC")
        .fetch_all(&state.db).await.unwrap_or_else(|_| vec![]);
    Json(orders)
}

// Sipariş Oluştur (Transaction: Stok Düşer)
async fn create_order(
    State(state): State<AppState>,
    Json(payload): Json<CreateOrder>,
) -> Result<Json<Order>, String> {
    
    let mut tx = state.db.begin().await.map_err(|_| "DB Hatası")?;

    // 1. Stok yeterli mi?
    let product: Product = sqlx::query_as("SELECT * FROM products WHERE id = $1")
        .bind(payload.product_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| "Ürün bulunamadı")?;

    if product.stock < payload.quantity {
        return Err("YETERSİZ STOK! Sipariş oluşturulamaz.".to_string());
    }

    // 2. Stoğu düş
    sqlx::query("UPDATE products SET stock = stock - $1 WHERE id = $2")
        .bind(payload.quantity)
        .bind(payload.product_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| "Stok düşülemedi")?;

    // 3. Siparişi kaydet
    let order = sqlx::query_as::<_, Order>(
        "INSERT INTO orders (product_id, customer, quantity) VALUES ($1, $2, $3) RETURNING *"
    )
    .bind(payload.product_id)
    .bind(payload.customer)
    .bind(payload.quantity)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| "Sipariş kaydedilemedi")?;

    tx.commit().await.map_err(|_| "İşlem onaylanamadı")?;

    Ok(Json(order))
}

// Sipariş İptali (Transaction: Stok İade Edilir)
async fn delete_order(
    State(state): State<AppState>,
    Path(id): Path<i32>,
) -> Result<Json<String>, String> {
    
    let mut tx = state.db.begin().await.map_err(|_| "DB Başlatma Hatası")?;

    // 1. Siparişi bul
    let order: Order = sqlx::query_as("SELECT * FROM orders WHERE id = $1")
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| "Sipariş bulunamadı")?;

    // 2. Stoğu iade et
    sqlx::query("UPDATE products SET stock = stock + $1 WHERE id = $2")
        .bind(order.quantity)
        .bind(order.product_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| "Stok iade edilemedi")?;

    // 3. Siparişi sil
    sqlx::query("DELETE FROM orders WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|_| "Sipariş silinemedi")?;

    tx.commit().await.map_err(|_| "İşlem onaylanamadı")?;

    Ok(Json(format!("Sipariş #{} iptal edildi ve stok iade edildi.", id)))
}