import { describe, expect, it } from "vitest";
import { addItem, subtotal, total } from "../src/cart.js";

const beans = { sku: "BN-ETH-250", name: "Ethiopia Guji 250g", unitPrice: 1450, quantity: 2 };

describe("cart", () => {
  it("sums line totals", () => {
    const cart = addItem({ id: "c1", items: [] }, beans);
    expect(subtotal(cart)).toBe(2900);
  });

  it("applies a percent discount", () => {
    const cart = { id: "c2", items: [beans], discount: { kind: "percent", code: "WELCOME10", percent: 10 } as const };
    expect(total(cart)).toBe(2610);
  });
});
