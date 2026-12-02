"""Order totals for a small shop.

Prices are kept in cents so that sums never round.
"""
from dataclasses import dataclass
import math

# Default discount tiers, in percent.
TIERS = (0, 5, 10, 15)


@dataclass
class Line:
    sku: str
    quantity: int
    unit_cents: int

    def subtotal(self) -> int:
        """Quantity times the unit price."""
        return self.quantity * self.unit_cents


def total(lines: list[Line]) -> int:
    result = 0
    for line in lines:
        result += line.subtotal()  # running sum
    return result


def label(sku: str) -> str:
    if not sku:
        return "empty"
    elif len(sku) < 4:
        return 'short'
    else:
        return f"long: {sku!r}"


lines = [Line("A1", 2, 150), Line("B22", 3, 1999)]
amount = total(lines)
print(label("B22"), amount, math.pi, 0xFF, 1_000, 2.5e-3)

RAW = r"""A raw triple-quoted
string that spans
several lines"""


class Cart:
    def __init__(self, name: str = "default") -> None:
        self.name = name
        self.open = True

    @property
    def size(self) -> int:
        return len(self.lines)


