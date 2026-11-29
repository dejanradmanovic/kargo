#!/bin/sh
# Removes inline `#[cfg(test)] mod tests` blocks from an lcov report.
#
# `--ignore-filename-regex` filters by path, so it drops `crates/*/tests/**`
# but never a test module inside the file it tests. `#[coverage(off)]` is
# nightly-only, so the records are stripped here instead.
#
#   filter-inline-test-coverage.sh --input lcov.raw.info --output lcov.info
#   filter-inline-test-coverage.sh -i lcov.raw.info --fail-under-lines 90
#
# Filtering is idempotent, so the gate can run as a second pass over either
# the raw or the filtered report.
set -u

INPUT=''
OUTPUT=''
SUMMARY=0
THRESHOLD=''

usage() {
    cat >&2 <<'EOF'
usage: filter-inline-test-coverage.sh --input <lcov> [--output <lcov>]
                                      [--summary] [--fail-under-lines <pct>]

  --input, -i             lcov report to read, as written by cargo llvm-cov
  --output, -o            path to write the filtered report to; omit to
                          discard it and only report the figure
  --summary               print a per-file table and a TOTAL row
  --fail-under-lines      exit 1 if filtered line coverage is below this
EOF
    exit 2
}

while [ $# -gt 0 ]; do
    case "$1" in
        --input|-i) [ $# -ge 2 ] || usage; INPUT="$2"; shift 2 ;;
        --output|-o) [ $# -ge 2 ] || usage; OUTPUT="$2"; shift 2 ;;
        --summary) SUMMARY=1; shift ;;
        --fail-under-lines) [ $# -ge 2 ] || usage; THRESHOLD="$2"; shift 2 ;;
        -h|--help) usage ;;
        *) echo "unknown argument: $1" >&2; usage ;;
    esac
done

[ -n "$INPUT" ] || usage

if [ ! -f "$INPUT" ]; then
    echo "filter-inline-test-coverage: no such report: $INPUT" >&2
    exit 1
fi

DISCARD_OUTPUT=0
if [ -z "$OUTPUT" ]; then
    OUTPUT="$INPUT.filtered.$$"
    DISCARD_OUTPUT=1
fi

# Buffered per record: FNDA carries a function name, not a line, so it can
# only be filtered once the FN lines have mapped names to lines.
awk -v out="$OUTPUT" -v summary="$SUMMARY" '
# `exit` still runs END, so the flag is what stops it reporting a part-read file.
function die(msg) {
    printf("filter-inline-test-coverage: %s\n", msg) > "/dev/stderr"
    failed = 1
    exit 1
}

# Returns the first line of the test module in a file, or 0 if it has none.
# Dies rather than guess when one cutoff line cannot describe the test region:
# cutting the wrong range would move the gate silently.
function check_file_shape(path,    line, start, closers, markers, lineno) {
    if (path in cutoff) return cutoff[path]

    start = 0; closers = 0; markers = 0; lineno = 0
    while ((getline line < path) > 0) {
        lineno++
        if (index(line, "#[cfg(test)]") > 0) {
            markers++
            if (start == 0) start = lineno
        }
        # Counted from the marker on: one closer is the test module, a
        # second means code follows it.
        if (start > 0 && line ~ /^}/) closers++
    }
    close(path)

    if (lineno == 0) {
        die(sprintf("cannot read source: %s", path))
    }
    if (markers > 1) {
        die(sprintf("%s has %d `#[cfg(test)]` markers; this filter assumes one. Merge the test modules, or move the tests to crates/<crate>/tests/.", path, markers))
    }
    if (start > 0 && closers != 1) {
        die(sprintf("%s has code after its `#[cfg(test)]` module (%d top-level closers follow it); the test module must be the last item in the file.", path, closers))
    }

    cutoff[path] = start
    return start
}

function reset(    i) {
    nfn = 0; nfnda = 0; nbr = 0; nda = 0
    delete fn_line; delete fn_name; delete fnda_count; delete fnda_name
    delete br_rec; delete br_line; delete da_line; delete da_count
    delete name_line
}

BEGIN { reset(); sf = "" }

/^SF:/ {
    sf = substr($0, 4)
    cut = check_file_shape(sf)
    reset()
    next
}

/^FN:/ {
    rest = substr($0, 4)
    c = index(rest, ",")
    nfn++
    fn_line[nfn] = substr(rest, 1, c - 1) + 0
    fn_name[nfn] = substr(rest, c + 1)
    name_line[fn_name[nfn]] = fn_line[nfn]
    next
}

/^FNDA:/ {
    rest = substr($0, 6)
    c = index(rest, ",")
    nfnda++
    fnda_count[nfnda] = substr(rest, 1, c - 1) + 0
    fnda_name[nfnda] = substr(rest, c + 1)
    next
}

/^BRDA:/ {
    rest = substr($0, 6)
    c = index(rest, ",")
    nbr++
    br_line[nbr] = substr(rest, 1, c - 1) + 0
    br_rec[nbr] = $0
    next
}

/^DA:/ {
    rest = substr($0, 4)
    c = index(rest, ",")
    nda++
    da_line[nda] = substr(rest, 1, c - 1) + 0
    da_count[nda] = substr(rest, c + 1) + 0
    next
}

# Recomputed from what survives, so the originals are dropped.
/^(LF|LH|FNF|FNH|BRF|BRH):/ { next }

/^end_of_record/ {
    if (sf == "") next

    printf("SF:%s\n", sf) > out

    fnf = 0; fnh = 0
    for (i = 1; i <= nfn; i++) {
        if (cut > 0 && fn_line[i] >= cut) continue
        printf("FN:%d,%s\n", fn_line[i], fn_name[i]) > out
        fnf++
    }
    for (i = 1; i <= nfnda; i++) {
        nm = fnda_name[i]
        if (!(nm in name_line)) continue
        if (cut > 0 && name_line[nm] >= cut) continue
        printf("FNDA:%d,%s\n", fnda_count[i], nm) > out
        if (fnda_count[i] > 0) fnh++
    }
    printf("FNF:%d\nFNH:%d\n", fnf, fnh) > out

    brf = 0; brh = 0
    for (i = 1; i <= nbr; i++) {
        if (cut > 0 && br_line[i] >= cut) continue
        printf("%s\n", br_rec[i]) > out
        brf++
        n = split(br_rec[i], parts, ",")
        if (parts[n] != "-" && parts[n] + 0 > 0) brh++
    }
    if (nbr > 0) printf("BRF:%d\nBRH:%d\n", brf, brh) > out

    lf = 0; lh = 0
    for (i = 1; i <= nda; i++) {
        if (cut > 0 && da_line[i] >= cut) continue
        printf("DA:%d,%d\n", da_line[i], da_count[i]) > out
        lf++
        if (da_count[i] > 0) lh++
    }
    printf("LF:%d\nLH:%d\nend_of_record\n", lf, lh) > out

    files++
    total_lf += lf
    total_lh += lh
    stripped += nda - lf
    if (summary) {
        key = sf
        sub(/^.*\/crates\//, "", key)
        file_lf[key] = lf; file_lh[key] = lh
        order[++norder] = key
    }
    sf = ""
    nfnda = 0
    next
}

{ next }

END {
    close(out)
    if (failed) exit 1
    if (summary) {
        printf("%-52s %7s %7s %8s\n", "FILE", "LINES", "MISSED", "COVER")
        for (i = 1; i <= norder; i++) {
            k = order[i]
            lf = file_lf[k]; lh = file_lh[k]
            if (lf == 0) continue
            printf("%-52s %7d %7d %7.2f%%\n", k, lf, lf - lh, 100.0 * lh / lf)
        }
        printf("%-52s %7s %7s %8s\n", "----", "-----", "------", "-----")
    }
    pct = total_lf > 0 ? 100.0 * total_lh / total_lf : 0
    printf("%-52s %7d %7d %7.2f%%\n", "TOTAL", total_lf, total_lf - total_lh, pct)
    printf("stripped %d inline-test lines from %d files\n", stripped, files) > "/dev/stderr"
    printf("%.4f\n", pct) > "/dev/stderr"
}
' "$INPUT" 2>"$OUTPUT.diag" || {
    cat "$OUTPUT.diag" >&2
    # A partial report would be read as a real measurement of a smaller workspace.
    rm -f "$OUTPUT.diag" "$OUTPUT"
    exit 1
}

# awk puts progress and the final percentage on stderr so the table owns stdout.
sed '$d' "$OUTPUT.diag" >&2
PCT=$(tail -n 1 "$OUTPUT.diag")
rm -f "$OUTPUT.diag"
# An `&&` chain would leave a false status behind, and with no threshold that
# status is the script's own.
if [ "$DISCARD_OUTPUT" -eq 1 ]; then
    rm -f "$OUTPUT"
fi

if [ -n "$THRESHOLD" ]; then
    if awk -v p="$PCT" -v t="$THRESHOLD" 'BEGIN { exit !(p + 0 < t + 0) }'; then
        echo "error: line coverage $PCT% is below the $THRESHOLD% threshold" >&2
        exit 1
    fi
    echo "line coverage $PCT% meets the $THRESHOLD% threshold" >&2
fi
