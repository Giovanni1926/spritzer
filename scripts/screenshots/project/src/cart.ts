import { Discount, applyDiscount } from "./discounts.js";

export interface CartItem {
  sku: string;
  name: string;
  unitPrice: number; // cents
  quantity: number;
}

export interface Cart {
  id: string;
  items: CartItem[];
  discount?: Discount;
}

/** Total of a single line, in cents. */
export function lineTotal(item: CartItem): number {
  return item.unitPrice * item.quantity;
}

/** Cart subtotal before discounts. */
export function subtotal(cart: Cart): number {
  return cart.items.reduce((sum, item) => sum + lineTotal(item), 0);
}

/** Amount to pay: subtotal minus the discount, never below zero. */
export function total(cart: Cart): number {
  const gross = subtotal(cart);
  if (!cart.discount) {
    return gross;
  }
  return Math.max(0, gross - applyDiscount(cart.discount, gross));
}

export function addItem(cart: Cart, item: CartItem): Cart {
  const existing = cart.items.find((i) => i.sku === item.sku);
  if (existing) {
    existing.quantity += item.quantity;
    return cart;
  }
  return { ...cart, items: [...cart.items, item] };
}

export function removeItem(cart: Cart, sku: string): Cart {
  return { ...cart, items: cart.items.filter((i) => i.sku !== sku) };
}
