// Order totals for a small shop.
#include <cstdint>
#include <string>
#include <vector>

/* Prices are kept in cents so that
   sums never round. */
namespace shop {

struct Line {
    std::string sku;
    unsigned quantity = 0;
    std::int64_t unit_cents = 0;
};

class Cart {
public:
    explicit Cart(std::string name) : name_(std::move(name)) {}

    std::int64_t total() const {
        std::int64_t sum = 0;
        for (const auto& line : lines_) {
            // Quantity times unit price.
            sum += static_cast<std::int64_t>(line.quantity) * line.unit_cents;
        }
        return sum;
    }

private:
    std::string name_;
    std::vector<Line> lines_;
};

constexpr double kTaxRate = 0.12;
const char* kGreeting = "Thanks for your order!";
const char* kRaw = R"(A raw string
spanning two lines)";

}  // namespace shop

int main() {
    shop::Cart cart{"main"};
    bool open = true;
    int64_t big = 0x1F + 1'000'000;
    if (open && big > 0) {
        return 0;
    }
    /* An unused branch
       for the demo. */
    return static_cast<int>(big % 7);
}

enum class Status : uint8_t {
    Open,
    Closed,
};

using Money = long double;
inline Money scale(Money v) { return v * 2.5e-3L; }
