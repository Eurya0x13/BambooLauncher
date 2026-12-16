export PYTHONDONTWRITEBYTECODE=1
# Shared by build-validation and standalone probes. Never record command lines
# (the packaging steps can contain signing credentials).
if [[ ${BAMBOO_BUILD_TIMING:-0} == 1 ]]; then
    base="$project_dir/target/build-perf"
    mkdir -p "$base"
    if [[ -z ${BAMBOO_TIMING_DIR:-} ]]; then
        BAMBOO_TIMING_DIR=$(mktemp -d "$base/run.XXXXXXXX")
        echo "Build timing: $BAMBOO_TIMING_DIR" >&2
    fi
    case "$(realpath -m "$BAMBOO_TIMING_DIR")/" in
        "$(realpath "$project_dir/target")/"*) ;;
        *) echo 'Timing files must be under target/' >&2; exit 2 ;;
    esac
    export BAMBOO_TIMING_DIR
    mkdir -p "$BAMBOO_TIMING_DIR"
fi

stage_end() {
    if [[ ${BAMBOO_BUILD_TIMING:-0} == 1 ]]; then
        printf '%s\t%s\t%s\n' "$1" "$2" "$EPOCHREALTIME" >> "$BAMBOO_TIMING_DIR/stages.tsv"
    fi
}

timed() {
    local name=$1 start=$EPOCHREALTIME
    shift
    "$@" || return "$?"
    stage_end "$name" "$start"
}
