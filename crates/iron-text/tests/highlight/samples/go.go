// Order totals for a small shop.
package orders

import "errors"

/* Prices are kept in cents so that
   sums never round. */
const greeting = "Thanks for your order!"

type Line struct {
	SKU       string
	Quantity  int
	UnitCents int64
}

// Total sums the lines of a cart.
func Total(lines []Line) int64 {
	var sum int64
	for _, line := range lines {
		// Quantity times unit price.
		sum += int64(line.Quantity) * line.UnitCents
	}
	return sum
}

func Discount(amount int64, percent int) (int64, error) {
	if percent > 100 {
		return 0, errors.New("percent above 100")
	}
	return amount - amount*int64(percent)/100, nil
}

var banner = `Order summary
  lines: 3
  total: 12`

type Status int

const (
	Open Status = iota
	Closed
)

func main() {
	lines := []Line{{SKU: "B22", Quantity: 3, UnitCents: 1999}}
	var ratio float64 = 0.5e2
	hex := 0xFF
	ch := 'x'
	for i := 0; i < 3; i++ {
		if i%2 == 0 {
			continue
		}
	}
	_, _, _, _ = Total(lines), ratio, hex, ch
}
