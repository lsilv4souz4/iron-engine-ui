// Totals for the shopping cart.
import { format } from "./money.js";

/**
 * Sums the lines of a cart.
 * Prices are in cents.
 */
export function total(lines) {
  let sum = 0;
  for (const line of lines) {
    // Quantity times unit price.
    sum += line.quantity * line.unitCents;
  }
  return sum;
}

export const discount = (amount, percent) => {
  if (percent > 100) {
    return null;
  }
  return amount - (amount * percent) / 100;
};

const GREETING = "Thanks for your order!";
const banner = `Order summary
  lines: ${1 + 2}
  total: ${format(12345)}`;

class Cart {
  #items = [];

  constructor(name = "default") {
    this.name = name;
    this.open = true;
  }

  add(sku, quantity, unitCents) {
    this.#items.push({ sku, quantity, unitCents });
    return this;
  }

  get size() {
    return this.#items.length;
  }
}

const cart = new Cart().add("B22", 3, 1999);
console.log(GREETING, cart.size, 0x1f, 3.5e2, undefined);

function legacy() {
  var flag = false;
  return flag ? 'yes' : 'no';
}

/* A block comment
   over several lines,
   closed here. */
export default { total, discount, banner, legacy };
