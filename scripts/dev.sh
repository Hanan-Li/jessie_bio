#!/usr/bin/env bash
# Run the whole platform on this machine, with one command:
#
#   scripts/dev.sh           # stub runs: no containers, results in seconds
#   scripts/dev.sh --real    # real runs: the modules' containers, with Docker
#
# Starts the development Postgres (scripts/dev-db.sh, unless DATABASE_URL is
# already set), the API on 127.0.0.1:8470, one agent (`agent serve`) and the
# web UI on http://localhost:3000. Ctrl-C stops them all.
#
# The first time, it also sets up something to play with: a compute
# environment `local`, an agent `this-machine` in it, a demo pipeline
# (FastQC → MultiQC) and a small demo dataset (two samples of paired reads).
# After that it reuses them. What it keeps between runs lives in `.dev/`
# (git-ignored): the development token, the agent's token, the demo reads,
# the agent's work directory, and each service's log.
#
# The agent reads data only from its data roots (docs/design/samplesheets.md
# §2): the demo reads' folder, plus any folders in JESSIE_DATA_ROOTS
# (colon-separated, like PATH), e.g. JESSIE_DATA_ROOTS=~/sequencing.
#
# Delete `.dev/` and the
# database volume to start over:
#
#   rm -rf .dev && docker rm -f jessie-postgres && docker volume rm jessie-pgdata
#
# Needs: cargo, npm (Node 22), Java 17+, Nextflow, curl, jq, sha256sum, and
# Docker (for the database, and for --real).
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
state="$repo/.dev"
api_url="http://127.0.0.1:8470"
mode=stub
case "${1:-}" in
    "") ;;
    --real) mode=real ;;
    -h|--help) sed -n '2,28p' "$0"; exit 0 ;;
    *) echo "unexpected argument: $1 (try --help)" >&2; exit 2 ;;
esac

say() { printf '\033[1m== %s\033[0m\n' "$*"; }
fail() { echo "dev: $*" >&2; exit 1; }

# Missing tools, all named at once rather than one failure at a time.
missing=()
for tool in cargo npm java nextflow curl jq sha256sum; do
    command -v "$tool" > /dev/null || missing+=("$tool")
done
if [ -z "${DATABASE_URL:-}" ] || [ "$mode" = real ]; then
    command -v docker > /dev/null || missing+=(docker)
fi
[ ${#missing[@]} -eq 0 ] || fail "missing: ${missing[*]} (README.md, Requirements)"

mkdir -p "$state/logs"

# The services run in the background, each in its own process group
# (`setsid`), so stopping one stops what it started too (npm starts Next,
# which starts its server). Stop them however this script ends.
pids=()
cleanup() {
    local status=$?
    trap - EXIT INT TERM
    if [ ${#pids[@]} -gt 0 ]; then
        echo
        say "stopping"
        for pid in "${pids[@]}"; do
            kill -TERM -- "-$pid" 2> /dev/null || true
        done
        wait 2> /dev/null || true
    fi
    exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

# Waits until a URL answers, or fails with the end of that service's log.
wait_for() {
    local url=$1 log=$2 pid=$3
    for _ in $(seq 1 120); do
        curl -sf "$url" > /dev/null 2>&1 && return 0
        kill -0 "$pid" 2> /dev/null || { tail -n 30 "$log" >&2; fail "it exited (log: $log)"; }
        sleep 0.5
    done
    tail -n 30 "$log" >&2
    fail "$url did not answer (log: $log)"
}

# A second copy (or a leftover API or web server) would answer the health
# checks below in place of the new one.
for port in 8470 3000; do
    if (exec 3<> "/dev/tcp/127.0.0.1/$port") 2> /dev/null; then
        fail "something is already listening on port $port (another scripts/dev.sh?)"
    fi
done

if [ -z "${DATABASE_URL:-}" ]; then
    say "database"
    "$repo/scripts/dev-db.sh"
    export DATABASE_URL=postgres://jessie:jessie@localhost:5433/jessie
fi

say "build the API and the agent"
(cd "$repo" && cargo build --quiet -p api -p agent)
api="$repo/target/debug/api"
agent="$repo/target/debug/agent"

# One development token, kept so the browser's sign-in stays the same.
[ -f "$state/dev-token" ] || head -c 16 /dev/urandom | sha256sum | cut -c1-32 > "$state/dev-token"
export JESSIE_DEV_TOKEN
JESSIE_DEV_TOKEN=$(cat "$state/dev-token")
auth="Authorization: Bearer $JESSIE_DEV_TOKEN"

say "start the API on $api_url"
# The API reads `nodes/` relative to where it starts, and applies the
# database migrations as it starts. Uploaded reports and logs are kept
# with the rest of this script's state.
export JESSIE_FILES_DIR="$state/files"
(cd "$repo" && exec setsid "$api") > "$state/logs/api.log" 2>&1 &
pids+=($!)
wait_for "$api_url/healthz" "$state/logs/api.log" "${pids[-1]}"

# The agent. Its token is printed only when it is created, so it is kept in
# `.dev/`; if the database was reset since, the agent is gone and a new one
# is created.
agent_id=$(cat "$state/agent-id" 2> /dev/null || true)
known=$(curl -sf "$api_url/api/compute-envs" -H "$auth" \
    | jq --arg id "$agent_id" '[.compute_envs[].agents[] | select(.id == $id)] | length')
if [ -z "$agent_id" ] || [ "$known" = 0 ] || [ ! -f "$state/agent-token" ]; then
    say "first run: create the environment \`local\` and the agent \`this-machine\`"
    curl -sf "$api_url/api/compute-envs" -H "$auth" \
        | jq -e '.compute_envs[] | select(.id == "local")' > /dev/null \
        || "$api" create-compute-env local --nextflow-version 26.10.5 --time-limit-secs 3600 > /dev/null
    # A suffix only if `this-machine` exists already (its token is lost).
    name=this-machine
    curl -sf "$api_url/api/compute-envs" -H "$auth" \
        | jq -e '.compute_envs[].agents[] | select(.name == "this-machine")' > /dev/null \
        && name="this-machine-$(head -c 2 /dev/urandom | od -An -tx1 | tr -d ' \n')"
    created=$("$api" create-agent local --name "$name")
    # "created agent <uuid> (<name>) in `<env>`" / "token (...): jat_..."
    awk '/^created agent/ {print $3}' <<< "$created" > "$state/agent-id"
    awk '/^token/ {print $NF}' <<< "$created" > "$state/agent-token"
    chmod 600 "$state/agent-token"
    agent_id=$(cat "$state/agent-id")
fi

# The demo pipeline and dataset, unless there are some already.
if ! curl -sf "$api_url/api/pipelines" -H "$auth" \
    | jq -e '.pipelines[] | select(.name == "Demo: FastQC and MultiQC")' > /dev/null; then
    say "first run: save the demo pipeline"
    jq -n --slurpfile canvas "$repo/crates/compiler/testdata/fastqc_multiqc.canvas.json" \
        '{name: "Demo: FastQC and MultiQC", canvas: $canvas[0]}' \
        | curl -sf -X POST "$api_url/api/pipelines" -H "$auth" \
            -H 'Content-Type: application/json' -d @- > /dev/null \
        || fail "could not save the demo pipeline"
fi
# Named after the agent unless it is the usual `this-machine`: an agent
# created because `.dev/` was deleted gets its own "Demo reads (…)", rather
# than a second dataset with the same name as the lost agent's.
agent_name=$(curl -sf "$api_url/api/compute-envs" -H "$auth" \
    | jq -r --arg id "$agent_id" '.compute_envs[].agents[] | select(.id == $id) | .name')
demo="Demo reads"
[ "$agent_name" = this-machine ] || demo="Demo reads ($agent_name)"
if ! curl -sf "$api_url/api/datasets" -H "$auth" \
    | jq -e --arg agent "$agent_id" \
        '.datasets[] | select(.location.agent_id == $agent and (.name | startswith("Demo reads")))' \
        > /dev/null; then
    say "first run: register the demo reads"
    mkdir -p "$state/demo-reads"
    samples=()
    # A few real-looking reads per file: enough for FastQC in --real mode,
    # and each file has its own digest.
    seed=1
    for sample in gut liver; do
        for read in 1 2; do
            seed=$((seed + 1))
            awk -v sample="$sample" -v read="$read" -v seed="$seed" 'BEGIN {
                srand(seed)
                for (n = 1; n <= 50; n++) {
                    bases = ""; quality = ""
                    for (i = 0; i < 60; i++) {
                        bases = bases substr("ACGT", int(rand() * 4) + 1, 1)
                        quality = quality "I"
                    }
                    printf "@%s_%d/%d\n%s\n+\n%s\n", sample, n, read, bases, quality
                }
            }' > "$state/demo-reads/${sample}_R${read}.fastq"
        done
        samples+=("$sample=$state/demo-reads/${sample}_R1.fastq,$state/demo-reads/${sample}_R2.fastq")
    done
    JESSIE_API="$api_url" "$repo/scripts/register-dataset.sh" \
        --name "$demo" --agent "$agent_id" "${samples[@]}" > /dev/null
fi

say "start the agent ($mode runs)"
stub=()
[ "$mode" = stub ] && stub=(--stub)
mkdir -p "$state/demo-reads"
data_roots=(--data-root "$state/demo-reads")
IFS=':' read -r -a extra_roots <<< "${JESSIE_DATA_ROOTS:-}"
for root in "${extra_roots[@]}"; do
    if [ -n "$root" ]; then data_roots+=(--data-root "$root"); fi
done
JESSIE_AGENT_TOKEN=$(cat "$state/agent-token") \
    setsid "$agent" serve --server "$api_url" --work-dir "$state/agent" \
        "${data_roots[@]}" "${stub[@]}" \
    > "$state/logs/agent.log" 2>&1 &
pids+=($!)
sleep 1
kill -0 "${pids[-1]}" 2> /dev/null \
    || { tail -n 30 "$state/logs/agent.log" >&2; fail "the agent exited"; }

say "start the web UI"
if [ ! -d "$repo/web/node_modules" ]; then
    (cd "$repo/web" && npm ci --no-audit --no-fund > "$state/logs/npm-ci.log" 2>&1) \
        || fail "npm ci failed (log: $state/logs/npm-ci.log)"
fi
(cd "$repo/web" && exec setsid npm run dev -- --port 3000) > "$state/logs/web.log" 2>&1 &
pids+=($!)
wait_for "http://localhost:3000/sign-in" "$state/logs/web.log" "${pids[-1]}"

cat << EOF

  Open http://localhost:3000 and sign in with this development token:

      $JESSIE_DEV_TOKEN

  To try it: Pipelines → "Demo: FastQC and MultiQC" → Run, in \`local\`,
  with "$demo". The run page follows it to the end.

  Logs: .dev/logs/{api,agent,web}.log     Stop: Ctrl-C

EOF

# Run until Ctrl-C, or until one of the services stops by itself.
wait -n "${pids[@]}" || true
fail "a service stopped; see .dev/logs/"
