# Save-expression reference

`saves` and `minimals` evaluate save expressions at different levels: **`saves` evaluates against a queue's complete outcome set**, whereas **`minimals` evaluates against each individual solution**.

## Exact save strings

Save outcomes list saved tetrominoes in deterministic Tetris order (`TILJSZO`) and preserve duplicate counts (`T`, `TI`, `TT`, `TTILSZ`). Every unused copy in the queue plus any undrawn piece in the final bag is counted; there is no 7-copies-per-piece limit.

## Operators & syntax

```text
T            contains T
TI           contains T and I in the same exact outcome
T||I         logical OR
T&&I         logical AND (under the command's evaluation level)
^T           avoid / complement condition
!T           negate / no-match condition
(T||I)&&!O   grouping
/TT/         JavaScript regular expression against exact save strings
```

- Whitespace outside `/.../` is ignored (`T I` equals `TI`); whitespace inside regex literals and `#alias` labels is preserved.
- Each `!` or `^` applies only to the immediately following atom or group (`!O&&T` equals `(!O)&&T`). Repeated identical prefixes cancel in pairs.
- Adjacent atoms or groups require `&&` or `||` (`T(I)` is a syntax error). Empty groups, missing operands, and unmatched parentheses raise `SyntaxError`. Invalid regex patterns fail on first evaluation.

## `saves`: queue-level semantics

For each queue, `saves` collects all exact save outcomes first and evaluates the expression against that set. For example, if a queue's possible save outcomes are `{ I, J }`:

```text
I       true
IJ      false   (no single outcome contains both)
I&&J    true    (both I and J are saveable, possibly via different outcomes)
^I      true    (J is an outcome that avoids I)
!I      false   (I is still possible)
```

Mixed `&&` and `||` without parentheses evaluate **left to right** at queue level (`T||I&&O` equals `(T||I)&&O`), reproducing `ezsaves percent` compatibility.

### `ALL` / omitted expression

Omitted `wantedSave`, `""`, or `"ALL"` returns all distinct exact save strings in `saveResults` (`{ save, success, total, percent }`). A queue can contribute to multiple entries.

### Multiple expressions & `#alias`

Comma-separated strings and arrays are equivalent:

```js
wantedSave: '^T,!T,T#T/I,I'
wantedSave: ['^T', '!T', 'T#T/I', 'I']
```

- Enumeration runs once; results are returned in input order in `wantedSaveResults`. `ALL` cannot be combined with other expressions.
- `expression#alias` attaches display metadata (`saveExpression`, `saveAlias`, `saveLabel`). Outside a regex literal, everything from `#` up to the next `,` is read as alias text, so `/` inside an alias does not start a regex.

## `minimals`: solution-level semantics

The `success` result field for `minimals` counts cases with a qualifying solution. `minimals` filters each concrete solution independently by its own exact saved multiset. For a single outcome:

- `^X` and `!X` are equivalent; `XY` and `X&&Y` are equivalent.
- Multiplicity is still exact (`T != TT != TTT`, and `/TT/` matches double-T).
- Precedence is unary prefixes first, then **`&&` before `||`** (`T||I&&O` equals `T||(I&&O)`).
- Omitted `wantedSave`, `""`, and `"ALL"` disable save filtering (fixed queues without a final bag are allowed; filtered `minimals` requires a final bag on every branch).

## Per-save commands

`per-save-minimals` and `per-save-all` group directly by the one unused piece and do not parse save expressions.
