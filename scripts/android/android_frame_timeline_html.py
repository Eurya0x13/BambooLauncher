#!/usr/bin/env python3
"""Render an offline queue occupancy and display cadence timeline from Android captures."""

import argparse
import json
import sys
from pathlib import Path

from android_frame_report import FRAME_SWAP, presentation_window, query


def milliseconds(timestamp, origin):
    return round((timestamp - origin) / 1_000_000, 6) if timestamp is not None else None


def frame_key(frame):
    return tuple(frame[field] for field in (
        "surface_generation", "surface_binding", "submission_sequence"))


def swappy_waits(processor, trace, rate):
    start, end = map(int, rate["window_boot_ns"])
    rows = query(processor, trace, f"""
        WITH swaps AS (
            SELECT s.ts, s.name, (
                SELECT a.id FROM ancestor_slice(s.id) a
                WHERE a.name='Bamboo Swappy swap' LIMIT 1
            ) AS outer_id
            FROM slice s JOIN thread_track tt ON s.track_id=tt.id JOIN thread t USING (utid)
            WHERE t.tid={int(rate["tid"])} AND s.ts BETWEEN {start} AND {end}
              AND s.name GLOB 'BAMBOO_FSWAP *'
        )
        SELECT n.name, n.ts-o.ts AS before_native_ns, EXISTS(
            SELECT 1 FROM descendant_slice(o.id) w
            WHERE w.name='lastFrameIncomplete' AND w.ts <= n.ts
        ) AS incomplete, EXISTS(
            SELECT 1 FROM descendant_slice(o.id) w
            WHERE w.name='Bamboo Swappy fence recovered' AND w.ts <= n.ts
        ) AS recovered
        FROM swaps n JOIN slice o ON o.id=n.outer_id
    """)
    waits = {}

    for row in rows:
        key = tuple(map(int, FRAME_SWAP.fullmatch(row["name"]).groups()[:3]))
        if key in waits:
            raise ValueError("duplicate submission identity in Swappy trace")

        waits[key] = {
            "beforeNativeMs": int(row["before_native_ns"]) / 1_000_000,
            "previousFenceIncomplete": row["incomplete"] == "1",
            "fenceRecovered": row["recovered"] == "1",
        }

    return waits


def queue_track(queue, name, origin):
    track = queue.get(name, {})

    return {
        "coverage": track.get("coverage_ratio"),
        "intervals": [[milliseconds(sample["start_monotonic_ns"], origin),
                       milliseconds(sample["end_monotonic_ns"], origin), sample["buffers"]]
                      for sample in track.get("intervals", [])],
    }


def load_run(directory, processor):
    (rate,) = json.loads((directory / "rates.json").read_text())
    capture = json.loads((directory / "capture.json").read_text())

    if capture.get("trace_data_loss"):
        raise ValueError("capture contains Perfetto data loss")

    presents, period, _ = presentation_window(directory)
    origin, end = presents[0], presents[-1]

    if rate["window_monotonic_ns"] != [origin, end]:
        raise ValueError("rate window does not match the SurfaceFlinger history")

    queue = rate.get("buffer_queue", {})
    if queue.get("surfaceflinger_layer") not in (None, capture["surfaceflinger_layer"]):
        raise ValueError("queue occupancy belongs to a different SurfaceFlinger layer")

    waits = {}
    if processor and rate["egl_swaps_in_swappy"]:
        waits = swappy_waits(processor, directory / "frames.pftrace", rate)

    matches = {}
    for frame in rate.get("frame_timeline", {}).get("frames", ()):
        if frame["surfaceflinger_exact_present_match"] is not True:
            continue

        timestamps = frame["timestamps"]
        present = timestamps["display_present"]["monotonic_ns"]
        matches[present] = {
            "egl": frame["egl_frame_id"],
            "swap": milliseconds(frame["swap_begin_monotonic_ns"], origin),
            "queue": milliseconds(frame["queue_buffer_complete_monotonic_ns"], origin),
            "gpu": milliseconds(timestamps["rendering_complete"]["monotonic_ns"], origin),
            "latch": milliseconds(timestamps["composition_latch"]["monotonic_ns"], origin),
            "target": milliseconds(frame.get("target_present_monotonic_ns"), origin),
            "wait": waits.get(frame_key(frame)),
        }

    gaps = [[milliseconds(current, origin), milliseconds(current, previous),
             (current - previous + period // 2) // period, matches.get(current)]
            for previous, current in zip(presents, presents[1:])]

    return {
        "name": directory.name,
        "backend": capture.get("observed_backend_by_swap_trace", "unknown"),
        "baseline": (capture.get("build", {}).get("frame_baseline") or {}).get("baseline"),
        "layer": capture["surfaceflinger_layer"],
        "duration": milliseconds(end, origin),
        "period": milliseconds(period, 0),
        "blast": queue_track(queue, "window_blast_occupancy", origin),
        "transactions": queue_track(queue, "surfaceflinger_buffer_transactions", origin),
        "gaps": gaps,
        "longGaps": sum(gap[2] >= 2 for gap in gaps),
    }


HTML = """<!doctype html>
<html lang="zh-CN">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Android 帧同步时间轴</title>
<style>
:root{color-scheme:light dark;--ink:#223036;--sub:#53616b;--paper:#f0f3f5;--panel:#fff;
--grid:#d5dde1;--blast:#087b79;--tx:#425f9a;--late:#a34810}
@media(prefers-color-scheme:dark){:root{--ink:#e6edf0;--sub:#aab6c1;--paper:#151d24;--panel:#1d2831;
--grid:#3c4c5a;--blast:#5bcac0;--tx:#a4baf8;--late:#ffab6b}}
*{box-sizing:border-box}
body{margin:0;color:var(--ink);background:var(--paper);font:14px/1.5 system-ui,sans-serif}
main{max-width:1120px;margin:auto;padding:24px}
h1{font-size:26px;margin:0 0 4px}h2{font-size:16px;margin:0}
header p{margin:0 0 16px;color:var(--sub)}
section, aside,.controls{background:var(--panel);border:1px solid var(--grid);padding:10px 14px}
.controls{display:flex;align-items:center;gap:12px;flex-wrap:wrap;margin-bottom:12px}
select,input,button{font:inherit}input[type=range]{flex:1;min-width:100px;accent-color:var(--blast)}
output{font-variant-numeric:tabular-nums;color:var(--sub);min-width:118px}
.legend{display:flex;gap:18px;flex-wrap:wrap;margin:0 0 12px;font-size:13px}
.legend span::before{content:"";display:inline-block;width:16px;height:3px;margin:0 5px 4px 0;
background:var(--line)}
.legend .marker::before{display:none}
section{margin-bottom:8px}section header{display:flex;gap:12px;align-items:baseline;flex-wrap:wrap}
section small{color:var(--sub);font-variant-numeric:tabular-nums}
canvas{display:block;width:100%;height:126px;cursor:crosshair}
aside{margin-top:14px}aside p{margin:4px 0 0}footer{font-size:12px;color:var(--sub);margin:14px 0}
@media(max-width:560px){main{padding:12px}h1{font-size:21px}}
</style>
<main>
<header>
  <h1>Android 帧同步时间轴</h1>
  <p>检查窗口缓冲区占用与实际上屏间隔。点击间隔轨道查看同帧的入队、GPU 完成与上屏时间。</p>
</header>
<div class="controls">
  <label>时间范围 <select id="zoom">
    <option value="120">120 ms</option><option value="500" selected>500 ms</option>
    <option value="1500">1.5 秒</option><option value="all">全部</option>
  </select></label>
  <label for="offset">起点</label><input id="offset" type="range" min="0" value="0" step="1">
  <output for="offset zoom" id="range"></output>
</div>
<div class="legend">
  <span style="--line:var(--blast)">BLAST 缓冲区占用</span>
  <span style="--line:var(--tx)">BufferTX 图层事务</span>
  <span style="--line:var(--ink)">实际上屏间隔</span>
  <span style="--line:var(--late)">跨至少两个刷新周期</span>
  <span class="marker"><b aria-hidden="true">▪</b> 上一帧 fence 未就绪</span>
  <span class="marker" style="color:var(--blast)"><b aria-hidden="true">○</b> fence 在宽限内就绪</span>
</div>
<div id="runs"></div>
<aside aria-live="polite">
  <h2>所选上屏事件</h2><p id="selected">选择任何一轮中的上屏事件。键盘聚焦轨道后可用左右方向键逐帧查看。</p>
</aside>
<footer>横轴为各轮从采样起点算起的时间。各轮独立采集，横轴对齐用于观察节奏。BLAST 和 BufferTX 分别计量不同阶段。
  间隔来自 SurfaceFlinger。GPU 完成和合成取帧只显示与实际上屏精确匹配的 EGL 时间戳。
  Swappy 标记表示同一次交换中记录到了上一帧 fence 未就绪。缺少轨道或时间戳时显示「—」。</footer>
</main>
<script type="application/json" id="data">__CAPTURE_DATA__</script>
<script>
'use strict';
const runs = JSON.parse(document.getElementById('data').textContent);
const zoom = document.getElementById('zoom');
const offset = document.getElementById('offset');
const range = document.getElementById('range');
const selected = document.getElementById('selected');
const duration = Math.max(...runs.map(run => run.duration));
const maxGap = Math.max(...runs.flatMap(run => run.gaps.map(gap => gap[1])));
const maxDepth = Math.max(1, ...runs.flatMap(run => [run.blast, run.transactions]
  .flatMap(track => track.intervals.map(interval => interval[2]))));
let focusedRun, frameIndex;
const colors = getComputedStyle(document.documentElement);
const color = name => colors.getPropertyValue('--' + name).trim();
const finite = (value, digits=2) => value == null ? '—' : Number(value).toFixed(digits);
const backend = {
  'system-egl':'系统 EGL', 'swappy-upstream':'上游 Swappy', 'swappy-bamboo':'Bamboo Swappy',
  'swappy':'Swappy'
};
const canvases = runs.map(run => {
  const card = document.createElement('section');
  const header = card.appendChild(document.createElement('header'));
  const title = header.appendChild(document.createElement('h2'));
  const observed = run.backend === 'swappy'
    ? backend[run.baseline] ?? backend.swappy : backend[run.backend] ?? run.backend;
  title.textContent = run.name + ' - ' + observed;
  const summary = header.appendChild(document.createElement('small'));
  const coverage = value => value == null ? '—' : (100 * value).toFixed(0) + '%';
  summary.textContent = finite(1000 / run.period,0) + ' Hz - 长间隔 ' + run.longGaps +
    '/' + run.gaps.length + ' - BLAST 覆盖 ' + coverage(run.blast.coverage) +
    ' - BufferTX 覆盖 ' + coverage(run.transactions.coverage);
  const canvas = card.appendChild(document.createElement('canvas'));
  canvas.setAttribute('tabindex', '0');
  canvas.setAttribute('aria-label', title.textContent + '，缓冲区占用和上屏间隔');
  canvas.addEventListener('click', event => {
    const {start, end} = bounds();
    const x = event.clientX - canvas.getBoundingClientRect().left;
    const t = start + (x - 55) / (canvas.clientWidth - 65) * (end - start);
    let best = 0;
    for (let i=1; i<run.gaps.length; i++) {
      if (Math.abs(run.gaps[i][0] - t) < Math.abs(run.gaps[best][0] - t)) best = i;
    }
    choose(run, best);
  });
  canvas.addEventListener('keydown', event => {
    if (!['ArrowRight', 'ArrowLeft'].includes(event.key)) return;
    event.preventDefault();
    const step = event.key === 'ArrowRight' ? 1 : -1;
    choose(run, focusedRun === run ? frameIndex + step
      : run.gaps.findIndex(gap => gap[0] >= bounds().start));
  });
  document.getElementById('runs').appendChild(card);
  return canvas;
});
function bounds() {
  const span = zoom.value === 'all' ? duration : Math.min(Number(zoom.value), duration);
  const start = Math.min(Number(offset.value), duration - span);
  return {start, end: start + span};
}
function choose(run, index) {
  focusedRun = run;
  frameIndex = Math.min(Math.max(index, 0), run.gaps.length - 1);
  const [time, gap, cycles, frame] = run.gaps[frameIndex];
  const {start, end} = bounds();
  if (time < start || time > end) offset.value = Math.round(time - (end - start) / 2);
  let details = run.name + ' - 上屏 ' + finite(time, 3) + ' ms - 间隔 ' + finite(gap, 3) + ' ms - ' +
    cycles + ' 个刷新周期';
  if (frame) {
    details += '。EGL 帧 ' + (frame.egl ?? '—');
    for (const [label, key] of [['交换','swap'],['入队','queue'],['GPU 完成','gpu'],['取帧','latch'],
      ['请求上屏','target']])
      details += ' - ' + label + ' ' + finite(frame[key], 3) + (frame[key] == null ? '' : ' ms');
    if (frame.wait) {
      details += '。Swappy 入口到原生交换 ' + finite(frame.wait.beforeNativeMs, 3) + ' ms';
      if (frame.wait.previousFenceIncomplete) details += ' - 上一帧 fence 未就绪';
      if (frame.wait.fenceRecovered) details += ' - fence 在宽限内就绪';
    }
  } else details += '。EGL 逐帧关联 —';
  selected.textContent = details;
  render();
}
function draw(run, canvas, start, end) {
  const width = canvas.clientWidth;
  const scale = window.devicePixelRatio || 1;
  canvas.width = width * scale;
  canvas.height = 126 * scale;
  const ctx = canvas.getContext('2d');
  ctx.scale(scale, scale);
  ctx.font = '11px system-ui, sans-serif';
  const left = 55, right = width - 10;
  const x = value => left + (value - start) / (end - start) * (right - left);
  function line(ax, ay, bx, by, ink) {
    ctx.strokeStyle = ink;
    ctx.beginPath();ctx.moveTo(ax, ay);ctx.lineTo(bx, by);ctx.stroke();
  }
  function label(value, px, py) {ctx.fillStyle=color('sub');ctx.fillText(value, px, py);}
  for (let tick=0; tick<=4; tick++) {
    const at = start + tick * (end - start) / 4;
    const tickX = x(at);
    line(tickX, 8, tickX, 109, color('grid'));
    const number = Math.round(at).toString();
    label(number, Math.min(tickX, width - ctx.measureText(number).width), 122);
  }
  label('BLAST ' + maxDepth, 0, 20); label('BufferTX', 0, 58); label('间隔 ms', 0, 97);
  line(left, 39, right, 39, color('grid')); line(left, 67, right, 67, color('grid'));
  function track(intervals, zero, trackHeight, ceiling, ink) {
    ctx.fillStyle = ink;
    for (const [a,b,depth] of intervals) {
      const from = Math.max(a, start), to = Math.min(b, end);
      if (to <= from) continue;
      const h = depth / ceiling * trackHeight;
      ctx.globalAlpha = .25;
      ctx.fillRect(x(from), zero - h, x(to)-x(from), h);
      ctx.globalAlpha = 1;
      line(x(from),zero-h,x(to),zero-h,ink);
    }
  }
  track(run.blast.intervals, 39, 28, maxDepth, color('blast'));
  track(run.transactions.intervals, 67, 20, maxDepth, color('tx'));
  const gapY = value => 108 - value / maxGap * 34;
  line(left, gapY(run.period), right, gapY(run.period), color('grid'));
  for (const [time,gap,cycles,frame] of run.gaps) {
    if (time < start || time > end) continue;
    const ink = color(cycles >= 2 ? 'late' : 'ink');
    line(x(time), 108, x(time), gapY(gap), ink);
    if (frame?.wait?.previousFenceIncomplete) {
      ctx.fillStyle = ink;
      ctx.fillRect(x(time) - 1.5, gapY(gap) - 2, 3, 3);
    }
    if (frame?.wait?.fenceRecovered) {
      ctx.strokeStyle = color('blast');
      ctx.beginPath();ctx.arc(x(time), gapY(gap) - 4.5, 2.5, 0, 2 * Math.PI);ctx.stroke();
    }
  }
  if (run === focusedRun) {
    const [time] = run.gaps[frameIndex];
    if (time >= start && time <= end) line(x(time), 6, x(time), 109, color('blast'));
  }
}
function render() {
  const {start, end} = bounds();
  offset.max = Math.ceil(duration - (end - start));
  offset.disabled = Number(offset.max) === 0;
  range.textContent = finite(start,0) + '–' + finite(end,0) + ' ms';
  runs.forEach((run,index) => draw(run, canvases[index], start, end));
}
offset.addEventListener('input', render);
zoom.addEventListener('change', render);
window.addEventListener('resize', render);
matchMedia('(prefers-color-scheme:dark)').addEventListener('change', render);
render();
</script>
</html>
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("captures", type=Path, nargs="+",
                        help="capture directories in comparison order")
    parser.add_argument("-o", "--output", required=True, type=Path)
    parser.add_argument("--trace-processor",
                        help="add per-frame Swappy fence marks from saved Perfetto traces")
    args = parser.parse_args()
    try:
        runs = [load_run(directory, args.trace_processor) for directory in args.captures]
        # Prevent embedded capture labels from terminating the JSON script element.
        data = json.dumps(runs, ensure_ascii=False, separators=(",", ":")).replace("<", "\\u003c")
        args.output.write_text(HTML.replace("__CAPTURE_DATA__", data), encoding="utf-8")
    except (OSError, KeyError, TypeError, ValueError) as error:
        print(f"Cannot render frame timeline: {error}", file=sys.stderr)
        return 1

    return 0


if __name__ == "__main__":
    sys.exit(main())
