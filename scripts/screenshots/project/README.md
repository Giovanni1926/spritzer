# Acme Shop

A small storefront API for the Acme coffee roastery: catalog, cart, discount codes and orders,
backed by SQLite in development.

## Quick start

```bash
npm install
npm run db:seed
npm run dev        # http://localhost:3000
```

## How an order flows

```mermaid
flowchart LR
    A[Browser] -->|POST /api/cart| B(Cart service)
    B --> C{Discount code?}
    C -->|valid| D[Apply discount]
    C -->|none| E[Checkout]
    D --> E
    E --> F[(SQLite)]
```

## Endpoints

| Method | Path | Description |
|---|---|---|
| `GET` | `/api/products` | Catalog with stock |
| `POST` | `/api/cart/items` | Add an item to the cart |
| `POST` | `/api/cart/discount` | Apply a discount code |
| `GET` | `/api/orders` | Latest orders |

## Roadmap

- [x] Cart with line totals
- [x] Orders report in `queries/top-customers.sql`
- [ ] Discount codes (`src/discounts.ts`)
- [ ] Email receipts

> Requests for manual testing are in `api/orders.http`.
