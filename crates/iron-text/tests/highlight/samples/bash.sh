#!/usr/bin/env bash
# Order report for a small shop.
# Runs nightly from cron; prints totals in cents.
set -euo pipefail

readonly GREETING="Thanks for your order!"
readonly MAX_LINES=250
ORDERS_DIR="${HOME}/orders"

# Sums the amount column of a CSV file.
sum_amounts() {
    local file="$1"
    local total=0
    while IFS=, read -r sku quantity unit_cents; do
        if [[ -z "$sku" || "$sku" == \#* ]]; then
            continue
        fi
        total=$((total + quantity * unit_cents))
    done < "$file"
    echo "$total"
}

label() {
    local sku="$1"
    case "$sku" in
        "") echo "empty" ;;
        ???) echo "short" ;;
        *) echo "long: $sku" ;;
    esac
}

<<'NOTE'
This heredoc block is not
run; it documents the
report format.
NOTE

if [ -d "$ORDERS_DIR" ]; then
    for file in "$ORDERS_DIR"/*.csv; do
        [ -e "$file" ] || continue
        amount=$(sum_amounts "$file")
        echo "$(basename "$file") $amount"
    done
else
    echo "no orders directory" >&2
    exit 1
fi

count=0
until [ "$count" -ge 3 ]; do
    count=$((count + 1))
done

message="$GREETING and $MAX_LINES lines"
echo "$message" | tr 'a-z' 'A-Z'
printf '%s\n' "$(label "B22")" 0x1F 3.5
exit 0
