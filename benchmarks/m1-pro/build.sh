set -e
swiftc -module-cache-path "$PWD/cache" thermal.swift -o thermal
for p in halite saltmill vanity 1miner; do
 (cd $p; if [ "$p" = 1miner ]; then cargo build --release --locked --features metal; else cargo build --release --locked; fi) > $p.instrumented 2>&1 || { tail -25 $p.instrumented; exit 1; }
 tail -1 $p.instrumented
done
