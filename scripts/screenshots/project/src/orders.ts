import { db } from "./db.js";

export interface Order {
  id: number;
  customer: string;
  total: number;
  status: "paid" | "shipped" | "refunded";
  createdAt: string;
}

export function latestOrders(limit = 20): Order[] {
  return db
    .prepare(
      `SELECT o.id, c.name AS customer, o.total, o.status, o.created_at AS createdAt
         FROM orders o JOIN customers c ON c.id = o.customer_id
        ORDER BY o.created_at DESC
        LIMIT ?`,
    )
    .all(limit) as Order[];
}
