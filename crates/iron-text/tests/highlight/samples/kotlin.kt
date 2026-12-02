// Order totals for a small shop.
package shop.orders

/* Prices are kept in cents so that
   sums never round. */
data class Line(val sku: String, val quantity: Int, val unitCents: Long)

const val GREETING = "Thanks for your order!"
const val MAX_LINES = 250

fun total(lines: List<Line>): Long {
    var sum = 0L
    for (line in lines) {
        // Quantity times unit price.
        sum += line.quantity * line.unitCents
    }
    return sum
}

fun label(sku: String): String = when {
    sku.isEmpty() -> "empty"
    sku.length < 4 -> "short"
    else -> "long: $sku"
}

val banner = """
    Order summary
      lines: 3
      total: ${12}
""".trimIndent()

sealed class Status {
    object Open : Status()
    object Closed : Status()
}

class Cart(private val name: String = "default") {
    private val items = mutableListOf<Line>()
    var open: Boolean = true

    fun add(line: Line): Cart {
        items.add(line)
        return this
    }
}

fun main(args: Array<String>) {
    val cart = Cart("main").add(Line("B22", 3, 1999L))
    val big = 0xFF + 1_000
    val ratio = 2.5e-3
    println("$GREETING ${label("B22")} ${total(listOf())} $big $ratio")
    println(cart.open && big > 0 || null == null)
}
