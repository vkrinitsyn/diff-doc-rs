#!/usr/bin/env bash
# Copyright (c) 2024 Vladimir Krinitsyn (DBinvent.com)
#
# diff_doc end to end: the `diff_doc` command line on the crate's own cases, as a user runs it.
# Each case of tests/json, tests/txt and tests/formats/* is a base and two changes of it, `a` and
# `b`; with a `result` the two must not intersect and Base + A + B = Base + B + A = result,
# without one they must intersect (tests/README, the library's tests of the same cases). Here
# each step is a run of the binary on files. GitHub Actions runs it (.github/workflows/e2e.yml)
# with the binary built for line coverage; by hand: `cargo build --features bson`, then e2e/run.sh.
#
# ## What is asserted, for every case
#
# X1 diff_doc diff base a, diff base b: a difference each (exit 1), written as JSON
# X2 diff_doc check A B: disjoint (0) when the case has a result, intersecting (1) when not
# X3 with a result: apply A then B, and B then A - each the result, in the case's own format
# X4 diff_doc diff base base: no difference (exit 0)
# X5 JSON: a document applied with no change is the same document, read by another parser - a
#    string that looks like a number stays a string
# B1 BSON (feature bson): a JSON case made BSON, diffed and applied the same way
set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/.." && pwd)"
BIN="${DIFF_DOC_BIN:-$ROOT/target/debug/diff_doc}"
WORK="${E2E_WORK:-$(mktemp -d /tmp/diff-doc-e2e.XXXXXX)}"
mkdir -p "$WORK"
export LANG=C

PASS=0; FAIL=0
ok() { PASS=$((PASS + 1)); }
bad() { FAIL=$((FAIL + 1)); echo "  FAIL $*"; }
dd() { "$BIN" "$@" 2>>"$WORK/stderr.log"; }
# the same document: both read by the binary itself - a diff of the two is empty
same() { dd diff "$1" "$2" --format "$3" >/dev/null; }

echo "== diff_doc e2e: $("$BIN" -V 2>&1), work in $WORK"
cases=0
for dir in "$ROOT"/tests/json/*/ "$ROOT"/tests/txt/*/ "$ROOT"/tests/formats/*/; do
	base="$(ls "$dir" | grep -m1 '^base\.')" || continue
	ext="${base#base.}"
	case "$ext" in json|yaml|yml|toml|xml) fmt="$ext" ;; *) fmt=text ;; esac
	name="$(basename "$(dirname "$dir")")/$(basename "$dir")"
	w="$WORK/$(echo "$name" | tr '/' '_')"; mkdir -p "$w"
	cases=$((cases + 1))
	B="$dir/base.$ext"; A="$dir/a.$ext"; C="$dir/b.$ext"; R="$dir/result.$ext"
	# X1
	dd diff "$B" "$A" --format "$fmt" -o "$w/A.json"; rc=$?
	[ "$rc" = 1 ] && ok || bad "X1 $name: diff base a exit $rc"
	dd diff "$B" "$C" --format "$fmt" -o "$w/B.json"; rc=$?
	[ "$rc" = 1 ] && ok || bad "X1 $name: diff base b exit $rc"
	# X2
	dd check "$w/A.json" "$w/B.json" >/dev/null; rc=$?
	if [ -f "$R" ]; then
		[ "$rc" = 0 ] && ok || bad "X2 $name: a and b should be disjoint, check exit $rc"
		# X3
		dd apply "$B" "$w/A.json" --format "$fmt" -o "$w/a1.$ext" && dd apply "$w/a1.$ext" "$w/B.json" --format "$fmt" -o "$w/ab.$ext" \
			&& same "$w/ab.$ext" "$R" "$fmt" && ok || bad "X3 $name: base + A + B is not the result"
		dd apply "$B" "$w/B.json" --format "$fmt" -o "$w/b1.$ext" && dd apply "$w/b1.$ext" "$w/A.json" --format "$fmt" -o "$w/ba.$ext" \
			&& same "$w/ba.$ext" "$R" "$fmt" && ok || bad "X3 $name: base + B + A is not the result"
	else
		[ "$rc" = 1 ] && ok || bad "X2 $name: a and b should intersect, check exit $rc"
	fi
	# X4
	same "$B" "$B" "$fmt" && ok || bad "X4 $name: base and base differ"
	# X5 JSON: what no change touches comes out as it went in - a string stays a string, a
	# number keeps its digits (read by Python, not by diff_doc)
	if [ "$fmt" = json ]; then
		dd diff "$C" "$C" -o "$w/none.json"
		dd apply "$C" "$w/none.json" -o "$w/kept.json"
		python3 -c 'import json, sys
from decimal import Decimal
load = lambda f: json.load(open(f), parse_float=Decimal, parse_int=Decimal)
sys.exit(0 if load(sys.argv[1]) == load(sys.argv[2]) else 1)' "$C" "$w/kept.json" && ok \
			|| bad "X5 $name: b.json applied with no change is not b.json: $(diff <(python3 -m json.tool --sort-keys "$C") <(python3 -m json.tool --sort-keys "$w/kept.json") | grep '^[<>]' | head -2 | tr '\n' ' ')"
	fi
done
[ "$cases" -gt 10 ] && ok || bad "only $cases cases found"

# ── B1 BSON ─────────────────────────────────────────────────────────────────
if "$BIN" diff "$WORK/none.bson" "$WORK/none.bson" 2>&1 | grep -q 'DD-E607'; then
	echo "  (BSON: diff_doc built without the bson feature - skipped)"
else
	tobson() { python3 -c 'import json, sys
def enc(o):
    import struct
    def el(k, v):
        k = k.encode() + b"\0"
        if isinstance(v, bool): return b"\x08" + k + (b"\x01" if v else b"\x00")
        if isinstance(v, int): return b"\x12" + k + struct.pack("<q", v)
        if isinstance(v, float): return b"\x01" + k + struct.pack("<d", v)
        if isinstance(v, str): s = v.encode() + b"\0"; return b"\x02" + k + struct.pack("<i", len(s)) + s
        if v is None: return b"\x0a" + k
        if isinstance(v, list): return b"\x04" + k + enc({str(i): x for i, x in enumerate(v)})
        return b"\x03" + k + enc(v)
    body = b"".join(el(k, v) for k, v in o.items())
    return struct.pack("<i", len(body) + 5) + body + b"\0"
sys.stdout.buffer.write(enc(json.load(open(sys.argv[1]))))' "$1" > "$2"; }
	n=0
	for dir in "$ROOT"/tests/json/*/; do
		[ -f "$dir/result.json" ] || continue
		w="$WORK/bson_$(basename "$dir")"; mkdir -p "$w"
		python3 -c 'import json,sys; sys.exit(0 if isinstance(json.load(open(sys.argv[1])), dict) else 1)' "$dir/base.json" || continue
		for f in base a b result; do tobson "$dir/$f.json" "$w/$f.bson"; done
		dd diff "$w/base.bson" "$w/a.bson" -o "$w/A.json"; dd diff "$w/base.bson" "$w/b.bson" -o "$w/B.json"
		dd apply "$w/base.bson" "$w/A.json" -o "$w/a1.bson" && dd apply "$w/a1.bson" "$w/B.json" -o "$w/ab.bson" \
			&& same "$w/ab.bson" "$w/result.bson" bson && ok || bad "B1 $(basename "$dir"): base + A + B is not the result, in BSON"
		n=$((n + 1))
	done
	[ "$n" -gt 0 ] && ok || bad "B1 no JSON case of a map to make BSON of"
fi

echo "== e2e: $PASS passed, $FAIL failed ($cases cases)"
[ "$FAIL" = 0 ]
