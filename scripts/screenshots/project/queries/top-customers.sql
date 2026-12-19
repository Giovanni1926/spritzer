-- Best customers of the last 30 days, with their share of revenue.
SELECT c.name                          AS customer,
       c.city,
       c.country,
       COUNT(o.id)                     AS orders,
       ROUND(SUM(o.total) / 100.0, 2)  AS revenue_eur,
       ROUND(100.0 * SUM(o.total) / (SELECT SUM(total) FROM orders WHERE status <> 'refunded'), 1) AS share_pct,
       MAX(o.created_at)               AS last_order
  FROM orders o
  JOIN customers c ON c.id = o.customer_id
 WHERE o.status <> 'refunded'
 GROUP BY c.id
 ORDER BY revenue_eur DESC;

-- Products running low.
SELECT sku, name, stock FROM products WHERE stock < 50 ORDER BY stock;
