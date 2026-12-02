<?php
// Order totals for a small shop.
declare(strict_types=1);

namespace Shop\Orders;

/*
 * Prices are kept in cents so that
 * sums never round.
 */
const GREETING = "Thanks for your order!";

final class Line
{
    public function __construct(
        private string $sku,
        private int $quantity,
        private int $unitCents,
    ) {
    }

    public function subtotal(): int
    {
        # Quantity times unit price.
        return $this->quantity * $this->unitCents;
    }
}

function label(string $sku): string
{
    return match (true) {
        $sku === '' => 'empty',
        strlen($sku) < 4 => 'short',
        default => "long: {$sku}",
    };
}

$banner = <<<TEXT
Order summary
  lines: 3
  total: 12
TEXT;

$cart = [new Line("B22", 3, 1999)];
$hex = 0xFF + 1_000;
$ratio = 2.5e-3;
$open = true && !false;
echo GREETING, ' ', $hex, PHP_EOL;
echo $open ? "yes" : "no", $ratio, null ?? 'none';
