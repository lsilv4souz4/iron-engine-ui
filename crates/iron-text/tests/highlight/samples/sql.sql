-- Orders report for the last month.
-- Amounts are stored in cents.
CREATE TABLE orders (
    id INTEGER PRIMARY KEY,
    customer VARCHAR(80) NOT NULL,
    amount_cents INT NOT NULL DEFAULT 0,
    created_at DATE
);

/* Seed data: two sample rows
   for the report tests. */
INSERT INTO orders (id, customer, amount_cents, created_at)
VALUES (1, 'Ana', 19990, '2026-10-02'),
       (2, 'Bruno', 5000, '2026-10-15'),
       (3, 'O''Neil', 125, NULL);

SELECT customer,
       COUNT(*) AS orders_count,
       SUM(amount_cents) / 100.0 AS total_reais
FROM orders
WHERE created_at >= '2026-10-01'
  AND amount_cents > 0
GROUP BY customer
HAVING COUNT(*) >= 1
ORDER BY total_reais DESC
LIMIT 10;

UPDATE orders
   SET amount_cents = amount_cents * 110 / 100
 WHERE customer LIKE 'A%'
   AND created_at IS NOT NULL;

-- Remove old drafts.
DELETE FROM orders WHERE id IN (1, 2, 3) OR amount_cents = 0;

SELECT o.id, c.name
  FROM orders AS o
  LEFT JOIN customers AS c ON c.id = o.customer_id
 WHERE c.name IS NULL
   AND o.created_at BETWEEN '2026-01-01' AND '2026-12-31';

CREATE INDEX idx_orders_created ON orders (created_at);

SELECT CASE WHEN amount_cents > 10000 THEN 'big' ELSE 'small' END AS size
FROM orders;

-- End of the report script.
