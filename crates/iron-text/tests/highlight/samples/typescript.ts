// Typed totals for the shopping cart.
import { format } from "./money";

export interface Line {
  readonly sku: string;
  quantity: number;
  unitCents: number;
}

/* Prices are in cents, so the sums never
   round. */
export type Percent = 0 | 5 | 10 | 15;

export function total(lines: ReadonlyArray<Line>): number {
  let sum: number = 0;
  for (const line of lines) {
    // Quantity times unit price.
    sum += line.quantity * line.unitCents;
  }
  return sum;
}

export enum Status {
  Open = "open",
  Closed = "closed",
}

const GREETING: string = 'Thanks for your order!';
const summary = `Order summary
  lines: ${3}
  total: ${format(12345)}`;

class Cart<T extends Line> {
  private items: T[] = [];

  add(item: T): this {
    this.items.push(item);
    return this;
  }

  get size(): number {
    return this.items.length;
  }
}

const cart = new Cart<Line>().add({ sku: "B22", quantity: 3, unitCents: 1999 });
const flag: boolean = true;
console.log(GREETING, cart.size, 42n, 1_000, flag, Status.Open);

export function label(value: unknown): string {
  if (typeof value === "string") {
    return value as string;
  }
  return "unknown";
}
