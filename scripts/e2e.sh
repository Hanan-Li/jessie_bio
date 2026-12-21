#!/usr/bin/env bash
# End-to-end test of the control plane (docs/design/api.md, build order step 6).
#
# Starts the `api` server and an `agent serve` loop against a real
# Postgres, launches the test canvas through the UI endpoints, waits for the
# run to succeed, and checks what the API recorded against the files on
# disk: every task completed, and every output digest is the sha256 of the
# file it names.
#
# Runs are stub runs (`--stub`): each module's `stub:` block makes
# placeholder outputs, so no containers or real data are needed. The rest
# is real: HTTP, the queue, leases, heartbeats, blobs, Nextflow, hashing.
#
# Needs: cargo, Java 17+, Nextflow, curl, jq, sha256sum, and DATABASE_URL
# pointing at a Postgres the script may write to. It creates its own compute
# environment and agent (with a random suffix), so a development database
# that already holds data is fine.
#
#   export DATABASE_URL=postgres://jessie:jessie@localhost:5433/jessie
#   scripts/e2e.sh
#
# JESSIE_E2E_LISTEN sets the API's address (default 127.0.0.1:8471, next to
# the development server's 8470); JESSIE_E2E_TIMEOUT_SECS how long to wait
# for the run (default 300).
set -euo pipefail

: "${DATABASE_URL:?set DATABASE_URL to a Postgres the test may write to}"
repo=$(cd "$(dirname "$0")/.." && pwd)
listen="${JESSIE_E2E_LISTEN:-127.0.0.1:8471}"
api_url="http://$listen"
timeout_secs="${JESSIE_E2E_TIMEOUT_SECS:-300}"
work=$(mktemp -d)

# Started in the background below; stopped, and their logs shown on a
# failure, however the script ends.
api_pid=""
agent_pid=""
cleanup() {
    local status=$?
    for pid in $agent_pid $api_pid; do
        kill -TERM "$pid" 2>/dev/null || true
    done
    wait 2>/dev/null || true
    if [ "$status" -ne 0 ]; then
        for log in api agent; do
            if [ -f "$work/$log.log" ]; then
                echo "---- $log log (last 50 lines) ----" >&2
                tail -n 50 "$work/$log.log" >&2
            fi
        done
    fi
    rm -rf "$work"
    exit "$status"
}
trap cleanup EXIT

fail() {
    echo "e2e: $*" >&2
    exit 1
}

echo "== build"
(cd "$repo" && cargo build --quiet --locked -p api -p agent)
api="$repo/target/debug/api"
agent="$repo/target/debug/agent"

echo "== start the API on $api_url"
JESSIE_DEV_TOKEN=$(head -c 16 /dev/urandom | sha256sum | cut -c1-32)
export JESSIE_DEV_TOKEN
# The API reads `nodes/` relative to where it starts. Uploaded reports go
# to the test's own directory, checked at the end.
export JESSIE_FILES_DIR="$work/files"
(cd "$repo" && exec "$api" --listen "$listen") > "$work/api.log" 2>&1 &
api_pid=$!
for _ in $(seq 1 60); do
    curl -sf "$api_url/healthz" > /dev/null && break
    kill -0 "$api_pid" 2>/dev/null || fail "the API exited during startup"
    sleep 0.5
done
curl -sf "$api_url/healthz" > /dev/null || fail "the API did not become healthy"

echo "== create a compute environment and an agent"
suffix=$(head -c 4 /dev/urandom | od -An -tx1 | tr -d ' \n')
env_id="e2e-$suffix"
"$api" create-compute-env "$env_id" --nextflow-version 26.10.5 > /dev/null
created=$("$api" create-agent "$env_id" --name "e2e-agent-$suffix")
# "created agent <uuid> (<name>) in `<env>`" / "token (...): jat_..."
agent_id=$(awk '/^created agent/ {print $3}' <<< "$created")
JESSIE_AGENT_TOKEN=$(awk '/^token/ {print $NF}' <<< "$created")
[[ "$JESSIE_AGENT_TOKEN" == jat_* ]] || fail "could not read the agent token from: $created"

auth="Authorization: Bearer $JESSIE_DEV_TOKEN"
# POST a JSON body to a UI endpoint; print the reply, fail on an HTTP error.
post() {
    curl -sS --fail-with-body -X POST "$api_url$1" -H "$auth" \
        -H 'Content-Type: application/json' -d "$2" \
        || fail "POST $1 failed"
}

echo "== save the test canvas as a pipeline"
canvas="$repo/crates/compiler/testdata/fastqc_multiqc.canvas.json"
pipeline_version=$(post /api/pipelines \
    "$(jq -n --slurpfile canvas "$canvas" '{name: "e2e QC", canvas: $canvas[0]}')" \
    | jq -r .pipeline_version_id)

echo "== register a dataset (2 samples, paired reads)"
mkdir "$work/data"
samples=()
for sample in S1 S2; do
    # Different contents per file, so each has its own digest.
    echo "@$sample R1" > "$work/data/${sample}_R1.fastq"
    echo "@$sample R2" > "$work/data/${sample}_R2.fastq"
    samples+=("$sample=$work/data/${sample}_R1.fastq,$work/data/${sample}_R2.fastq")
done
dataset=$(JESSIE_API="$api_url" "$repo/scripts/register-dataset.sh" \
    --name "e2e reads" --agent "$agent_id" "${samples[@]}" 2> /dev/null)

echo "== launch"
run=$(post /api/runs "$(jq -n --arg pv "$pipeline_version" --arg env "$env_id" --arg ds "$dataset" \
    '{pipeline_version_id: $pv, compute_env: $env, inputs: {fastqc_1__reads: $ds}}')" \
    | jq -r .run_id)
echo "run $run"

echo "== agent serve --stub"
export JESSIE_AGENT_TOKEN
"$agent" serve --server "$api_url" --work-dir "$work/agent" \
    --cache-dir "$work/blobs" --references-dir "$work/references" \
    --data-root "$work/data" --stub \
    > "$work/agent.log" 2>&1 &
agent_pid=$!

# Wait for run $1 to end; leaves its status in $status and $state.
wait_for_run() {
    local deadline=$((SECONDS + timeout_secs))
    while :; do
        status=$(curl -sS --fail-with-body "$api_url/api/runs/$1" -H "$auth") \
            || fail "GET /api/runs/$1 failed: $status"
        state=$(jq -r .state <<< "$status")
        [ "$state" != running ] && break
        kill -0 "$agent_pid" 2>/dev/null || fail "agent serve exited while the run was running"
        [ "$SECONDS" -lt "$deadline" ] || fail "the run was still running after ${timeout_secs}s"
        sleep 1
    done
}

echo "== wait for the run to finish (up to ${timeout_secs}s)"
wait_for_run "$run"
echo "$status" > "$work/status.json"
[ "$state" = succeeded ] || fail "the run ended $state: $(jq -c '.jobs' <<< "$status")"

echo "== check the run status"
# fastqc on two samples, then multiqc once.
tasks=$(jq '[.jobs[].tasks[]] | length' <<< "$status")
completed=$(jq '[.jobs[].tasks[] | select(.status == "completed")] | length' <<< "$status")
[ "$tasks" -eq 3 ] || fail "expected 3 tasks, found $tasks"
[ "$completed" -eq 3 ] || fail "expected 3 completed tasks, found $completed"
jq -e --arg agent "$agent_id" '[.jobs[] | .state == "succeeded" and .agent_id == $agent] | all' \
    <<< "$status" > /dev/null || fail "not every job succeeded on the e2e agent"

# html and zip per sample, one MultiQC report.
outputs=$(jq '[.jobs[].outputs[]] | length' <<< "$status")
[ "$outputs" -eq 5 ] || fail "expected 5 outputs, found $outputs"
for name in fastqc_1__html fastqc_1__zip; do
    for sample in S1 S2; do
        jq -e --arg n "$name" --arg s "$sample" \
            '[.jobs[].outputs[] | select(.name == $n and .sample == $s)] | length == 1' \
            <<< "$status" > /dev/null || fail "no $name output for $sample"
    done
done
jq -e '[.jobs[].outputs[] | select(.name == "multiqc_1__report")] | length == 1' \
    <<< "$status" > /dev/null || fail "no multiqc_1__report output"

echo "== check every output digest against the file on disk"
while IFS=$'\t' read -r uri digest size; do
    path="${uri#file://}"
    [ -f "$path" ] || fail "output $uri is not on disk"
    actual="sha256:$(sha256sum "$path" | cut -d' ' -f1)"
    [ "$actual" = "$digest" ] || fail "$uri: the API recorded $digest, the file is $actual"
    [ "$(stat -c %s "$path")" = "$size" ] || fail "$uri: the API recorded $size bytes"
done < <(jq -r '.jobs[].outputs[] | [.uri, .digest, .size] | @tsv' <<< "$status")

echo "== check the reports were uploaded (docs/design/reports.md)"
# Every HTML report (FastQC per sample, MultiQC) is in the API's file
# store, by digest, with the same bytes as on the agent's disk.
reports=0
while IFS=$'\t' read -r uri digest; do
    hex="${digest#sha256:}"
    stored="$JESSIE_FILES_DIR/sha256/${hex:0:2}/${hex:2}"
    [ -f "$stored" ] || fail "report $uri ($digest) was not uploaded"
    cmp -s "$stored" "${uri#file://}" || fail "the uploaded $uri differs from the file on disk"
    reports=$((reports + 1))
done < <(jq -r '.jobs[].outputs[] | select(.name | endswith("__html") or endswith("__report"))
                | [.uri, .digest] | @tsv' <<< "$status")
[ "$reports" -eq 3 ] || fail "expected 3 reports, found $reports"

echo "== the quantification pipeline (docs/design/quantification.md)"
# A Reference step (the test genome, downloaded from GitHub), fastp, Salmon
# index and quant (directory outputs), and MultiQC fed by three steps.
canvas="$repo/crates/compiler/testdata/rnaseq_quant.canvas.json"
quant_version=$(post /api/pipelines \
    "$(jq -n --slurpfile canvas "$canvas" '{name: "e2e quantification", canvas: $canvas[0]}')" \
    | jq -r .pipeline_version_id)
run=$(post /api/runs "$(jq -n --arg pv "$quant_version" --arg env "$env_id" --arg ds "$dataset" \
    '{pipeline_version_id: $pv, compute_env: $env, inputs: {fastp_1__reads: $ds}}')" \
    | jq -r .run_id)
echo "run $run"
wait_for_run "$run"
echo "$status" > "$work/quant-status.json"
[ "$state" = succeeded ] || fail "the quantification run ended $state: $(jq -c '.jobs' <<< "$status")"

# fastp, FastQC and Salmon quant per sample, one index, one MultiQC.
tasks=$(jq '[.jobs[].tasks[] | select(.status == "completed")] | length' <<< "$status")
[ "$tasks" -eq 8 ] || fail "expected 8 completed tasks, found $tasks"

# The transcriptome was downloaded once, into the reference store, and is
# what the Reference step's spec says it is.
spec="$repo/nodes/reference_genome/0.1.0/spec.json"
want=$(jq -r '.execution.genomes.test_yeast.files.transcriptome.digest' "$spec")
stored=$(find "$work/references/sha256" -type f -name transcriptome.fasta)
[ -n "$stored" ] || fail "the test transcriptome was not downloaded into the reference store"
[ "sha256:$(sha256sum "$stored" | cut -d' ' -f1)" = "$want" ] \
    || fail "the downloaded transcriptome doesn't match its digest"

# The index is a directory output: one item, a directory on disk.
index=$(jq -r '.jobs[].outputs[] | select(.name == "salmon_index_1__index") | .uri' <<< "$status")
[ -d "${index#file://}" ] || fail "salmon_index_1__index is not a directory: $index"

echo "== a dataset outside the agent's data roots is refused (docs/design/samplesheets.md §2)"
# The script can register any path; the agent must still refuse to read it.
mkdir "$work/outside"
echo "@X R1" > "$work/outside/X_R1.fastq"
echo "@X R2" > "$work/outside/X_R2.fastq"
outside=$(JESSIE_API="$api_url" "$repo/scripts/register-dataset.sh" \
    --name "e2e outside" --agent "$agent_id" \
    "X=$work/outside/X_R1.fastq,$work/outside/X_R2.fastq" 2> /dev/null)
run=$(post /api/runs "$(jq -n --arg pv "$pipeline_version" --arg env "$env_id" --arg ds "$outside" \
    '{pipeline_version_id: $pv, compute_env: $env, inputs: {fastqc_1__reads: $ds}}')" \
    | jq -r .run_id)
wait_for_run "$run"
[ "$state" = failed ] || fail "a run reading outside the data roots ended $state"
jq -e '[.jobs[].warnings[] | select(contains("outside this agent'"'"'s data roots"))] | length == 2' \
    <<< "$status" > /dev/null || fail "expected two 'outside the data roots' warnings: $(jq -c '.jobs' <<< "$status")"
# A bad lease isn't retried: one attempt.
jq -e '[.jobs[] | .attempt == 1] | all' <<< "$status" > /dev/null \
    || fail "a bad lease was retried: $(jq -c '[.jobs[].attempt]' <<< "$status")"

echo "== browse and scan the data root (docs/design/samplesheets.md §3)"
# The agent reports its data roots on its inventory polls, resolved.
root=$(curl -sS --fail-with-body "$api_url/api/compute-envs" -H "$auth" \
    | jq -r --arg agent "$agent_id" '.compute_envs[].agents[] | select(.id == $agent) | .data_roots[0]')
[ "$root" = "$(realpath "$work/data")" ] || fail "the agent reported data root '$root'"

# Ask for a browse or scan of the root; leaves the finished request in $inventory.
inventory_of() {
    local id deadline=$((SECONDS + 30))
    id=$(post /api/inventories "$(jq -n --arg a "$agent_id" --arg r "$root" --arg k "$1" \
        '{agent_id: $a, kind: $k, root: $r, path: ""}')" | jq -r .inventory_id)
    while :; do
        inventory=$(curl -sS --fail-with-body "$api_url/api/inventories/$id" -H "$auth") \
            || fail "GET /api/inventories/$id failed: $inventory"
        case $(jq -r .state <<< "$inventory") in
            done) return ;;
            failed) fail "the $1 failed: $(jq -r .error <<< "$inventory")" ;;
        esac
        [ "$SECONDS" -lt "$deadline" ] || fail "the $1 was not done after 30s"
        sleep 0.5
    done
}

inventory_of browse
jq -e '[.listing.files[].name] == ["S1_R1.fastq", "S1_R2.fastq", "S2_R1.fastq", "S2_R2.fastq"]' \
    <<< "$inventory" > /dev/null || fail "unexpected browse listing: $(jq -c .listing <<< "$inventory")"

inventory_of scan
[ "$(jq '.scan.files | length' <<< "$inventory")" -eq 4 ] \
    || fail "expected 4 scanned files: $(jq -c .scan <<< "$inventory")"
while IFS=$'\t' read -r path digest; do
    [ "sha256:$(sha256sum "$path" | cut -d' ' -f1)" = "$digest" ] \
        || fail "the scan recorded $digest for $path"
done < <(jq -r '.scan.files[] | [.path, .digest] | @tsv' <<< "$inventory")

echo "== single-end reads through the Standard RNA-seq template (docs/design/samplesheets.md §7)"
# Its steps take paired or single-end reads; launch settles them from the
# dataset. (After the scan above, which expects only the paired files.)
mkdir "$work/data/single"
for sample in S1 S2; do
    echo "@$sample single" > "$work/data/single/$sample.fastq"
done
single=$(JESSIE_API="$api_url" "$repo/scripts/register-dataset.sh" \
    --name "e2e single-end" --agent "$agent_id" \
    "S1=$work/data/single/S1.fastq" "S2=$work/data/single/S2.fastq" 2> /dev/null)
template_version=$(post /api/pipelines \
    "$(jq '{name: "e2e template", canvas: .canvas}' "$repo/templates/rnaseq_quant.json")" \
    | jq -r .pipeline_version_id)
run=$(post /api/runs "$(jq -n --arg pv "$template_version" --arg env "$env_id" --arg ds "$single" \
    '{pipeline_version_id: $pv, compute_env: $env, inputs: {fastp_1__reads: $ds}}')" \
    | jq -r .run_id)
wait_for_run "$run"
[ "$state" = succeeded ] || fail "the single-end run ended $state: $(jq -c '.jobs' <<< "$status")"
tasks=$(jq '[.jobs[].tasks[] | select(.status == "completed")] | length' <<< "$status")
[ "$tasks" -eq 8 ] || fail "expected 8 completed single-end tasks, found $tasks"
# fastp wrote one trimmed file per sample, not a pair.
trimmed=$(jq '[.jobs[].outputs[] | select(.name == "fastp_1__reads")] | length' <<< "$status")
[ "$trimmed" -eq 2 ] || fail "expected one trimmed file per sample, found $trimmed"

echo "== a dataset file changed after it was added is refused (docs/design/samplesheets.md §6)"
mkdir "$work/data/changed"
echo "@C R1" > "$work/data/changed/C_R1.fastq"
echo "@C R2" > "$work/data/changed/C_R2.fastq"
changed=$(JESSIE_API="$api_url" "$repo/scripts/register-dataset.sh" \
    --name "e2e changed" --agent "$agent_id" \
    "C=$work/data/changed/C_R1.fastq,$work/data/changed/C_R2.fastq" 2> /dev/null)
# Same size, different bytes: only the digest shows it.
echo "@X R1" > "$work/data/changed/C_R1.fastq"
run=$(post /api/runs "$(jq -n --arg pv "$pipeline_version" --arg env "$env_id" --arg ds "$changed" \
    '{pipeline_version_id: $pv, compute_env: $env, inputs: {fastqc_1__reads: $ds}}')" \
    | jq -r .run_id)
wait_for_run "$run"
[ "$state" = failed ] || fail "a run on a changed dataset file ended $state"
jq -e '[.jobs[].warnings[] | select(contains("C_R1.fastq has changed"))] | length == 1' \
    <<< "$status" > /dev/null || fail "expected a 'has changed' warning: $(jq -c '.jobs' <<< "$status")"

echo "e2e OK"
