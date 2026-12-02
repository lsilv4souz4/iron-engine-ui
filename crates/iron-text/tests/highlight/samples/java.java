// Order totals for a small shop.
package shop.orders;

import java.util.ArrayList;
import java.util.List;

/**
 * A line of an order.
 * Prices are kept in cents.
 */
public final class Line {
    private final String sku;
    private final int quantity;
    private final long unitCents;

    public Line(String sku, int quantity, long unitCents) {
        this.sku = sku;
        this.quantity = quantity;
        this.unitCents = unitCents;
    }

    public long subtotal() {
        // Quantity times unit price.
        return quantity * unitCents;
    }
}

public class Cart {
    private final List<Line> lines = new ArrayList<>();
    private boolean open = true;

    public long total() {
        long sum = 0L;
        for (Line line : lines) {
            sum += line.subtotal();
        }
        return sum;
    }

    /* A block comment
       over several lines,
       closed here. */
    @Override
    public String toString() {
        String banner = """
            Order summary
              lines: 3
            """;
        return banner + total() + (open ? " open" : " closed");
    }
}

