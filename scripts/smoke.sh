#!/usr/bin/env bash
set -euo pipefail

BACKEND_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BASE_URL="${BASE_URL:-http://127.0.0.1:3000}"

export DATABASE_URL="${DATABASE_URL:-postgres://fevzi:gizlisifre@127.0.0.1:5432/shipfex}"
export JWT_SECRET="${JWT_SECRET:-dev-secret}"
export ACCESS_TOKEN_MINUTES="${ACCESS_TOKEN_MINUTES:-60}"
export REFRESH_TOKEN_DAYS="${REFRESH_TOKEN_DAYS:-7}"

cd "$BACKEND_DIR"

if lsof -nP -iTCP:3000 -sTCP:LISTEN >/dev/null 2>&1; then
  echo "Port 3000 already in use; please stop the process first."
  lsof -nP -iTCP:3000 -sTCP:LISTEN || true
  exit 1
fi

echo "== Build backend =="
cargo build -q

echo "== Start backend (detached) =="
LOG_FILE="/tmp/shipfex-backend.smoke.$$.log"
./target/debug/shipfex-backend >"$LOG_FILE" 2>&1 &
PID=$!
trap 'kill "$PID" >/dev/null 2>&1 || true' EXIT

echo "backend_pid=$PID"

echo "== Wait for health =="
for _ in $(seq 1 60); do
  if curl -fsS --max-time 1 "$BASE_URL/" >/dev/null 2>&1; then
    echo "backend_ready=true"
    break
  fi
  if ! kill -0 "$PID" >/dev/null 2>&1; then
    echo "backend_exited_early=true"
    tail -n 120 "$LOG_FILE" || true
    exit 1
  fi
  sleep 0.25
done

if ! curl -fsS --max-time 1 "$BASE_URL/" >/dev/null 2>&1; then
  echo "backend_ready=false"
  tail -n 120 "$LOG_FILE" || true
  exit 1
fi

echo "== Health =="
curl -sS "$BASE_URL/"; echo

TS=$(date +%s)
MERCHANT_EMAIL="merchant_${TS}@example.com"
ADMIN_EMAIL="admin_${TS}@example.com"
PASS="password123"

echo "== Signup merchant: $MERCHANT_EMAIL =="
MERCHANT_HTTP=$(curl -sS -w "\n__STATUS__:%{http_code}\n" -X POST "$BASE_URL/auth/signup" -H 'Content-Type: application/json' \
  -d "{\"email\":\"$MERCHANT_EMAIL\",\"password\":\"$PASS\",\"role\":\"MERCHANT\",\"company_name\":\"Acme Co\"}")
MERCHANT_STATUS=$(echo "$MERCHANT_HTTP" | awk -F: '/^__STATUS__:/ {print $2}' | tail -n 1)
MERCHANT_RESP=$(echo "$MERCHANT_HTTP" | sed '/^__STATUS__:/d')

echo "merchant_signup_status=$MERCHANT_STATUS"

if [[ -z "${MERCHANT_RESP//[[:space:]]/}" ]]; then
  echo "merchant_signup_empty_body=true"
  echo "== Backend log tail =="
  tail -n 200 "$LOG_FILE" || true
  exit 1
fi

echo "merchant_signup_body_prefix=$(printf '%s' "$MERCHANT_RESP" | head -c 120)"

if [[ "$MERCHANT_STATUS" != 2* ]]; then
  echo "merchant_signup_failed status=$MERCHANT_STATUS"
  echo "$MERCHANT_RESP"
  echo "== Backend log tail =="
  tail -n 120 "$LOG_FILE" || true
  exit 1
fi

echo "$MERCHANT_RESP" | python3 -c "import json,sys; r=json.load(sys.stdin); print('merchant_user_id=', r['user']['id']); print('merchant_id=', r['user']['merchant_id']); print('role=', r['user']['role'])"

MERCHANT_TOKEN=$(echo "$MERCHANT_RESP" | python3 -c "import sys,json; r=json.load(sys.stdin); print(r['tokens']['access_token'])")
MERCHANT_ID=$(echo "$MERCHANT_RESP" | python3 -c "import sys,json; r=json.load(sys.stdin); print(r['user']['merchant_id'])")

echo "== Create product =="
PROD_RESP=$(curl -sS -X POST "$BASE_URL/merchant/products" -H 'Content-Type: application/json' -H "Authorization: Bearer $MERCHANT_TOKEN" \
  -d "{\"name\":\"Widget\",\"sku\":\"WID-$TS\",\"price_cents\":1299,\"currency\":\"USD\"}")

echo "$PROD_RESP" | python3 -c "import json,sys; r=json.load(sys.stdin); print('product_id=', r['id']); print('sku=', r['sku'])"

PRODUCT_ID=$(echo "$PROD_RESP" | python3 -c "import sys,json; r=json.load(sys.stdin); print(r['id'])")

echo "== Signup superadmin: $ADMIN_EMAIL =="
ADMIN_RESP=$(curl -sS -X POST "$BASE_URL/auth/signup" -H 'Content-Type: application/json' \
  -d "{\"email\":\"$ADMIN_EMAIL\",\"password\":\"$PASS\",\"role\":\"SUPERADMIN\"}")
ADMIN_TOKEN=$(echo "$ADMIN_RESP" | python3 -c "import sys,json; r=json.load(sys.stdin); print(r['tokens']['access_token'])")

echo "== Create warehouse =="
WH_RESP=$(curl -sS -X POST "$BASE_URL/admin/warehouses" -H 'Content-Type: application/json' -H "Authorization: Bearer $ADMIN_TOKEN" \
  -d "{\"name\":\"Main Warehouse\"}")

echo "$WH_RESP" | python3 -c "import json,sys; r=json.load(sys.stdin); print('warehouse_id=', r['id']); print('name=', r['name'])"

WAREHOUSE_ID=$(echo "$WH_RESP" | python3 -c "import sys,json; r=json.load(sys.stdin); print(r['id'])")

echo "== Adjust inventory +10 =="
ADJ_RESP=$(curl -sS -X POST "$BASE_URL/warehouse/$WAREHOUSE_ID/inventory/adjustments" -H 'Content-Type: application/json' -H "Authorization: Bearer $ADMIN_TOKEN" \
  -d "{\"product_id\":$PRODUCT_ID,\"merchant_id\":\"$MERCHANT_ID\",\"quantity_delta\":10,\"notes\":\"initial stock\"}")

echo "$ADJ_RESP" | python3 -m json.tool

echo "== Merchant inventory summary =="
curl -sS -X GET "$BASE_URL/merchant/inventory" -H "Authorization: Bearer $MERCHANT_TOKEN" | python3 -m json.tool

echo "== Create order (qty 2) =="
ORDER_HTTP=$(curl -sS -w "\n__STATUS__:%{http_code}\n" -X POST "$BASE_URL/merchant/orders" -H 'Content-Type: application/json' -H "Authorization: Bearer $MERCHANT_TOKEN" \
  -d "{\"customer\":\"John Doe\",\"items\":[{\"product_id\":$PRODUCT_ID,\"quantity\":2}],\"channel\":\"MANUAL\"}")
ORDER_STATUS=$(echo "$ORDER_HTTP" | awk -F: '/^__STATUS__:/ {print $2}' | tail -n 1)
ORDER_RESP=$(echo "$ORDER_HTTP" | sed '/^__STATUS__:/d')

echo "order_create_status=$ORDER_STATUS"
if [[ "$ORDER_STATUS" != 2* ]]; then
  echo "order_create_failed status=$ORDER_STATUS"
  echo "$ORDER_RESP"
  echo "== Backend log tail =="
  tail -n 200 "$LOG_FILE" || true
  exit 1
fi

echo "$ORDER_RESP" | python3 -c "import json,sys; r=json.load(sys.stdin); print('order_id=', r['order']['id']); print('status=', r['order']['status']); print('allocated_warehouse_id=', r.get('allocated_warehouse_id')); print('items_count=', len(r.get('items',[])))"

echo "== Warehouse tasks =="
curl -sS -X GET "$BASE_URL/warehouse/$WAREHOUSE_ID/tasks" -H "Authorization: Bearer $ADMIN_TOKEN" | python3 -m json.tool | head -n 120

echo "OK: smoke test complete"

echo "== Backend log tail =="
tail -n 60 "$LOG_FILE" || true
