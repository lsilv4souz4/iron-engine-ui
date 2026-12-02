// Order totals for a small shop.
import Foundation

/* Prices are kept in cents so that
   sums never round. */
struct Line {
    let sku: String
    let quantity: Int
    let unitCents: Int64
}

let greeting = "Thanks for your order!"
let maxLines: Int = 250

func total(_ lines: [Line]) -> Int64 {
    var sum: Int64 = 0
    for line in lines {
        // Quantity times unit price.
        sum += Int64(line.quantity) * line.unitCents
    }
    return sum
}

func label(_ sku: String) -> String {
    switch sku.count {
    case 0:
        return "empty"
    case 1...3:
        return "short"
    default:
        return "long: \(sku)"
    }
}

let banner = """
    Order summary
      lines: 3
      total: \(12)
    """

enum Status {
    case open
    case closed(reason: String)
}

class Cart {
    private var items: [Line] = []

    func add(_ line: Line) {
        items.append(line)
    }
}

let cart = Cart()
let ratio: Double = 2.5e-3
let hex = 0xFF + 1_000
var flag: Bool? = nil
print(greeting, total([]), ratio, hex, flag ?? true, maxLines)
