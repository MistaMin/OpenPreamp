"""cmp.py ref.txt new.txt: per case, the measurements that moved, new minus ref (dB)."""
import sys
def load(p):
    rows = [l.split() for l in open(p) if l.strip()]
    return rows[0][1:], {r[0]: [float(v) for v in r[1:]] for r in rows[1:]}
cols, a = load(sys.argv[1]); _, b = load(sys.argv[2])
tol = float(sys.argv[3]) if len(sys.argv) > 3 else 0.005
for case in a:
    if case not in b: continue
    moved = [(c, x, y) for c, x, y in zip(cols, a[case], b[case]) if abs(y - x) > tol]
    if not moved: print(f"{case:<20} no measurement moved by more than {tol} dB"); continue
    print(f"{case:<20} " + "; ".join(f"{c} {x:.2f} -> {y:.2f} ({y-x:+.3f})" for c, x, y in moved))
