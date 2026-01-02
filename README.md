# Shipfex Backend 🚚

Modern Rust-based Logistics Management API built with Axum and PostgreSQL.

## Quick Start

### Prerequisites
- Rust 1.70+
- Docker & Docker Compose
- PostgreSQL 16+ (via Docker)

### Setup

```bash
# 1. Start PostgreSQL
docker-compose up -d

# 2. Run the backend
cargo run
```

✅ Expected output:
```
>> ✅ Veritabanı Bağlı!
>> Shipfex Lojistik Sistemi Hazır: http://127.0.0.1:3000
```

## API Endpoints

### Products
```
GET    /products              → List all products
POST   /products              → Create product
DELETE /products/{id}         → Delete product
PATCH  /products/{id}/stock   → Update stock
```

### Orders
```
GET    /orders                → List all orders
POST   /orders                → Create order (decreases stock)
DELETE /orders/{id}           → Cancel order (refunds stock)
```

### Health
```
GET    /                      → Health check
```

## Environment Variables

Create `.env` file:
```
DATABASE_URL=postgres://fevzi:gizlisifre@localhost:5432/shipfex
```

## Architecture

### Tech Stack
- **Framework**: Axum (async web framework)
- **Database**: PostgreSQL (with SQLx for type-safe queries)
- **Async Runtime**: Tokio
- **Serialization**: Serde + serde_json
- **CORS**: tower-http

### Key Features
- ✅ Type-safe SQL queries with SQLx
- ✅ ACID transactions for orders
- ✅ CORS enabled for frontend communication
- ✅ Automatic table creation
- ✅ Stock validation and cascade deletes

## Development

```bash
# Check code
cargo check

# Run tests
cargo test

# Format code
cargo fmt

# Lint with clippy
cargo clippy

# Build for production
cargo build --release
```

## Database Management

```bash
# Connect to PostgreSQL
docker exec -it shipfex_db psql -U fevzi -d shipfex

# View tables
\dt

# Reset database
docker-compose down -v
docker-compose up -d
```

## Common Issues

**"DB Bağlantı Hatası: Docker çalışıyor mu?"**
→ Make sure PostgreSQL is running: `docker-compose up -d`

**"relation "products" already exists"**
→ Normal, tables are already created. Continue with requests.

## Project Structure

```
src/
├── main.rs          → API routes and handlers
└── models/          → Data structures (embedded in main.rs)
```

## Testing

Test the API with curl:

```bash
# Get health
curl http://localhost:3000/

# Create product
curl -X POST http://localhost:3000/products \
  -H "Content-Type: application/json" \
  -d '{"name":"Laptop","sku":"LAP-001","stock":50}'

# Get products
curl http://localhost:3000/products

# Create order
curl -X POST http://localhost:3000/orders \
  -H "Content-Type: application/json" \
  -d '{"customer":"Ahmet","product_id":1,"quantity":2}'
```

## Performance

- Connection pooling: Max 5 connections
- Async operations: Zero-copy request handling
- Indexed queries: Primary keys on id columns

## Security Notes

⚠️ **For Production:**
- Use environment variables for DATABASE_URL
- Enable HTTPS/TLS
- Add authentication middleware
- Validate all user inputs
- Use prepared statements (already using SQLx)

## Contributing

1. Ensure `cargo fmt` and `cargo clippy` pass
2. Write tests for new features
3. Update this README

## License

MIT

---

**Built with ❤️ in Rust**
