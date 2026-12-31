set -euo pipefail
git rev-parse HEAD > ci-out/head.txt
sudo fallocate -l 8G /swapfile2 && sudo chmod 600 /swapfile2 && sudo mkswap /swapfile2 >/dev/null && sudo swapon /swapfile2; free -g
export CARGO_BUILD_JOBS=2
cargo test -p phase-engine > ci-out/engine.txt 2>&1; echo "engine exit $?" | tee ci-out/engine.exit
cargo test -p phase-ai --test ai_quality ai_answers_every_scroll_rack_prompt > ci-out/ai.txt 2>&1; echo "ai exit $?" | tee ci-out/ai.exit
for f in engine ai; do echo "== $f"; grep -E "FAILED|panicked|^error" ci-out/$f.txt | tail -20; python3 -c "import re;t=open('ci-out/$f.txt').read();print('binaries',len(re.findall(r'^test result',t,re.M)),'passed',sum(int(x) for x in re.findall(r'test result: \w+\. (\d+) passed',t)),'failed',sum(int(x) for x in re.findall(r'(\d+) failed;',t)))"; done
true
