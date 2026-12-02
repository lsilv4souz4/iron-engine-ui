/* Order totals for a small shop.
 * Prices are kept in cents.
 */
#include <stdio.h>
#include <stdint.h>
#include "orders.h"

#define MAX_LINES 250
#define SCALE(x) ((x) * 100)

typedef struct {
    const char *sku;
    unsigned int quantity;
    int64_t unit_cents;
} Line;

static int64_t total(const Line *lines, size_t count)
{
    int64_t sum = 0;
    for (size_t i = 0; i < count; i++) {
        /* Quantity times unit price. */
        sum += (int64_t)lines[i].quantity * lines[i].unit_cents;
    }
    return sum;
}

int discount(int64_t amount, unsigned char percent, int64_t *out)
{
    if (percent > 100) {
        return -1;
    }
    *out = amount - (amount * percent) / 100;
    return 0;
}

const char *label(const char *sku)
{
    if (sku == NULL || sku[0] == '\0') {
        return "empty";
    }
    return "short";
}

static const char banner[] =
    "Order summary\n"
    "  lines: 3\n";

int main(int argc, char **argv)
{
    Line lines[] = { { "A1", 2, 150 }, { "B22", 3, 1999 } };
    int64_t amount = total(lines, 2);
    unsigned long big = 0xFFul + 1000;
    printf("%s %lld %lu\n", label("B22"), (long long)amount, big);
    if (amount > MAX_LINES * 1.5) {
        return 1;
    }
    return 0; /* success */
}
