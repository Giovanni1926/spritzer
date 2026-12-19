import { Hono } from "hono";
import { serve } from "@hono/node-server";
import { latestOrders } from "./orders.js";
import { findDiscount } from "./discounts.js";

const app = new Hono();

app.get("/api/orders", (c) => c.json(latestOrders()));

app.post("/api/cart/discount", async (c) => {
  const { code } = await c.req.json<{ code: string }>();
  const discount = findDiscount(code);
  return discount ? c.json(discount) : c.json({ error: "unknown code" }, 404);
});

serve({ fetch: app.fetch, port: Number(process.env.PORT ?? 3000) });
