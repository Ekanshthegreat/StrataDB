-- Choose the last revision known at each trade before removing deletions.
WITH revisions AS (
    SELECT t.seq AS trade, q.kind, q.ts, q.source_id, q.price
    FROM events t
    JOIN events q ON q.symbol = t.symbol AND q.ts <= t.ts AND q.seq < t.seq
    WHERE t.kind = 'T' AND q.kind IN ('Q', 'D')
    QUALIFY row_number() OVER (
        PARTITION BY t.seq, q.ts, q.source_id ORDER BY q.seq DESC
    ) = 1
), bids AS (
    SELECT trade, price
    FROM revisions
    WHERE kind = 'Q'
    QUALIFY row_number() OVER (
        PARTITION BY trade ORDER BY ts DESC, source_id DESC
    ) = 1
)
SELECT t.seq, b.price
FROM events t LEFT JOIN bids b ON t.seq = b.trade
WHERE t.kind = 'T'
ORDER BY t.seq
