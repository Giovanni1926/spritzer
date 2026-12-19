export type Discount =
  | { kind: "percent"; code: string; percent: number }
  | { kind: "fixed"; code: string; amount: number };

const CODES: Record<string, Discount> = {
  WELCOME10: { kind: "percent", code: "WELCOME10", percent: 10 },
  BEANS5: { kind: "fixed", code: "BEANS5", amount: 500 },
};

export function findDiscount(code: string): Discount | undefined {
  return CODES[code.trim().toUpperCase()];
}

/** Discount amount in cents for a cart subtotal. */
export function applyDiscount(discount: Discount, subtotal: number): number {
  switch (discount.kind) {
    case "percent":
      return Math.round((subtotal * discount.percent) / 100);
    case "fixed":
      return Math.min(discount.amount, subtotal);
  }
}
