# Orders

Welcome to the **orders** service. It totals a list of *lines* and
applies a discount when the cart is large enough.

<!-- Editorial note: keep this page in sync with the API docs. -->

## Quick start

1. Install the client with `cargo add orders`.
2. Create a cart with the `Cart::new()` call.
3. Add lines; each line has 3 fields: sku, quantity and price.

## Example

```rust
let cart = Cart::new();
cart.add("B22", 3, 1999);
println!("{}", cart.total());
```

## Discounts

- Ten percent off above 1000 (see [the rules](https://example.com/rules)).
- Fifteen percent off for members with ID 42.
- Gift cards are *not* combined with discounts.

> **Note:** totals are stored in cents, so 19.99 is written as 1999.

### Limits

| Field   | Max    |
|---------|--------|
| Lines   | 250    |
| Amount  | 99.999 |

Use `checkout()` only after the cart is ~~empty~~ final.

Ask the team at [support](mailto:support@example.com) for more.
