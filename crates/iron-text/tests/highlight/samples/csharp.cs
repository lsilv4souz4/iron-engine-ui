// Order totals for a small shop.
using System;
using System.Collections.Generic;

namespace Shop.Orders
{
    /* Prices are kept in cents so that
       sums never round. */
    public sealed class Line
    {
        public string Sku { get; init; } = string.Empty;
        public int Quantity { get; init; }
        public long UnitCents { get; init; }
    }

    public static class Totals
    {
        public const double TaxRate = 0.12;

        public static long Sum(IEnumerable<Line> lines)
        {
            long sum = 0;
            foreach (var line in lines)
            {
                // Quantity times unit price.
                sum += line.Quantity * line.UnitCents;
            }
            return sum;
        }

        public static string Label(string sku) => sku switch
        {
            "" => "empty",
            _ when sku.Length < 4 => "short",
            _ => $"long: {sku}",
        };

        public static string Banner => @"Order summary
  lines: 3
  total: 12";
    }

    public enum Status { Open, Closed }

    public class Cart
    {
        private readonly List<Line> items = new();

        [Obsolete("use Totals.Sum")]
        public bool IsOpen { get; set; } = true;

        public void Add(Line line) => items.Add(line);
    }

}
