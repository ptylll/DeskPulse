<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
import { size } from '../shared/format';

export interface TrendRow {
  name: string;
  paths: string[];
  bytes: number;
  today: number | null;
  week: number | null;
  month: number | null;
  spark: (number | null)[];
  flagged: boolean;
}

const props = defineProps<{ row: TrendRow; dates: string[] }>();
const emit = defineEmits<{ back: []; reveal: [path: string] }>();

/** 主图与增量图共用的水平留白：左侧留给纵轴刻度，右侧留一点余量。 */
const PAD_LEFT = 58;
const PAD_RIGHT = 14;
const MAIN_HEIGHT = 210;
const BAR_HEIGHT = 68;
const GAP = 10;

const shell = ref<HTMLElement>();
const width = ref(720);
/** 鼠标所在的列；-1 表示没有悬停。 */
const hover = ref(-1);

let observer: ResizeObserver | undefined;

onMounted(() => {
  if (!shell.value) return;
  observer = new ResizeObserver(entries => {
    const next = entries[0]?.contentRect.width ?? 0;
    if (next > 0) width.value = next;
  });
  observer.observe(shell.value);
  window.addEventListener('keydown', onEscape);
});

onBeforeUnmount(() => {
  observer?.disconnect();
  window.removeEventListener('keydown', onEscape);
});

function onEscape(event: KeyboardEvent): void {
  if (event.key !== 'Escape') return;
  event.stopPropagation();
  emit('back');
}

const count = computed(() => Math.max(props.row.spark.length, 1));
const innerWidth = computed(() => Math.max(160, width.value - PAD_LEFT - PAD_RIGHT));
const step = computed(() => innerWidth.value / Math.max(1, count.value - 1));

const known = computed(() => props.row.spark.filter((value): value is number => value !== null));
/** 上下各留 8% 余量。占用几乎只涨不跌，所以纵轴跟着数据走，不从 0 起。 */
const range = computed(() => {
  if (!known.value.length) return { min: 0, max: 1 };
  const min = Math.min(...known.value);
  const max = Math.max(...known.value);
  const pad = (max - min) * 0.08 || max * 0.04 || 1;
  return { min: Math.max(0, min - pad), max: max + pad };
});

const tooFew = computed(() => known.value.length < 2);

function pointX(index: number): number {
  return PAD_LEFT + index * step.value;
}

function mainY(value: number): number {
  const { min, max } = range.value;
  const span = max - min || 1;
  return 12 + (MAIN_HEIGHT - 34) * (1 - (value - min) / span);
}

/** 连续有值的日子串成一段；缺失日断开，不拿直线跨过去。 */
const segments = computed(() => {
  const out: { x: number; y: number }[][] = [];
  let current: { x: number; y: number }[] = [];
  props.row.spark.forEach((value, index) => {
    if (value === null) {
      if (current.length) out.push(current);
      current = [];
      return;
    }
    current.push({ x: pointX(index), y: mainY(value) });
  });
  if (current.length) out.push(current);
  return out;
});

const linePath = computed(() => segments.value
  .filter(segment => segment.length > 1)
  .map(segment => segment.map((point, index) => `${index ? 'L' : 'M'}${point.x.toFixed(1)} ${point.y.toFixed(1)}`).join(' '))
  .join(' '));

const areaPath = computed(() => segments.value
  .filter(segment => segment.length > 1)
  .map(segment => {
    const floor = mainY(range.value.min);
    const head = segment[0];
    const tail = segment[segment.length - 1];
    const body = segment.map(point => `L${point.x.toFixed(1)} ${point.y.toFixed(1)}`).join(' ');
    return `M${head.x.toFixed(1)} ${floor.toFixed(1)} ${body} L${tail.x.toFixed(1)} ${floor.toFixed(1)} Z`;
  })
  .join(' '));

/** 纵轴四条刻度，从上到下。 */
const ticks = computed(() => {
  const { min, max } = range.value;
  return [0, 1, 2, 3].map(index => {
    const value = max - ((max - min) * index) / 3;
    return { value, y: mainY(value) };
  });
});

/** 横轴只在首、中、末标日期，日期文本是 YYYY-MM-DD，只显示 MM-DD。 */
const xLabels = computed(() => {
  if (!props.dates.length) return [];
  const indexes = [...new Set([0, Math.floor((count.value - 1) / 2), count.value - 1])];
  return indexes.map(index => ({
    x: pointX(index),
    text: (props.dates[index] ?? '').slice(5),
  }));
});

/** 每日增量：相邻两天都有记录才算，正负分别画在基线上下。 */
const dailyDeltas = computed(() => props.row.spark.map((value, index) => {
  if (index === 0 || value === null) return null;
  const previous = props.row.spark[index - 1];
  if (previous === null) return null;
  return value - previous;
}));

const barRange = computed(() => {
  const values = dailyDeltas.value.filter((value): value is number => value !== null);
  const max = Math.max(1, ...values.map(Math.abs));
  return max;
});

const barBase = computed(() => GAP + MAIN_HEIGHT + 10 + BAR_HEIGHT / 2);

function barY(value: number): number {
  const half = BAR_HEIGHT / 2;
  return barBase.value - (value / barRange.value) * half;
}

const bars = computed(() => dailyDeltas.value
  .map((value, index) => (value === null ? null : { value, index }))
  .filter((entry): entry is { value: number; index: number } => entry !== null && entry.value !== 0)
  .map(entry => ({
    x: pointX(entry.index) - Math.min(6, step.value * 0.32),
    y: Math.min(barY(entry.value), barBase.value),
    height: Math.max(2, Math.abs(barY(entry.value) - barBase.value)),
    positive: entry.value > 0,
    index: entry.index,
  })));

const totalHeight = computed(() => barBase.value + BAR_HEIGHT / 2 + 12);

/** 悬停列的信息：日期、占用、较前一天的变化。 */
const tip = computed(() => {
  if (hover.value < 0 || tooFew.value) return null;
  const value = props.row.spark[hover.value] ?? null;
  return {
    x: pointX(hover.value),
    y: value === null ? null : mainY(value),
    date: props.dates[hover.value] ?? '',
    text: value === null ? '没有记录' : size(value),
    delta: dailyDeltas.value[hover.value] ?? null,
  };
});

/** 浮层贴在右侧时改成向左展开，避免被容器裁掉。 */
const tipStyle = computed(() => {
  const x = tip.value?.x ?? 0;
  const flip = x > width.value - 140;
  return {
    left: x + 'px',
    transform: flip ? 'translateX(calc(-100% - 10px))' : 'translateX(10px)',
  };
});

function onMove(event: PointerEvent): void {
  if (tooFew.value || !shell.value) return;
  const box = (event.currentTarget as SVGElement).getBoundingClientRect();
  const x = event.clientX - box.left;
  const index = Math.round((x - PAD_LEFT) / step.value);
  hover.value = Math.min(count.value - 1, Math.max(0, index));
}

function onLeave(): void {
  hover.value = -1;
}

function delta(value: number | null): string {
  if (value === null || !Number.isFinite(value)) return '—';
  if (Math.abs(value) < 512) return '0 B';
  return (value > 0 ? '+' : '−') + size(Math.abs(value));
}

/** 图形概述，给读屏用。 */
const summary = computed(() => {
  if (tooFew.value) return props.row.name + ' 的采样不足两天';
  const first = known.value[0];
  const last = known.value[known.value.length - 1];
  return `${props.row.name} 最近 ${known.value.length} 天占用从 ${size(first)} 到 ${size(last)}`;
});

const growth = computed(() => [
  { label: '今天', value: props.row.today },
  { label: '7 天', value: props.row.week },
  { label: '30 天', value: props.row.month },
]);
</script>

<template>
  <div class="trend-detail">
    <header class="trend-detail-head">
      <button type="button" class="trend-detail-back" @click="emit('back')">
        <span aria-hidden="true">←</span> 返回列表
      </button>
      <div class="trend-detail-title">
        <h2>
          <span v-if="row.flagged" class="trends-flag" aria-hidden="true">▲</span>
          {{ row.name }}
        </h2>
        <p>
          当前占用 <strong>{{ size(row.bytes) }}</strong>
          · 近 {{ count }} 天有 {{ known.length }} 天记录
        </p>
      </div>
      <dl class="trend-detail-deltas">
        <div v-for="item in growth" :key="item.label">
          <dt>{{ item.label }}</dt>
          <dd :data-trend="item.value === null ? 'flat' : item.value > 512 ? 'up' : item.value < -512 ? 'down' : 'flat'">
            {{ delta(item.value) }}
          </dd>
        </div>
      </dl>
    </header>

    <div ref="shell" class="trend-chart" :aria-label="summary">
      <p v-if="tooFew" class="trend-chart-empty">
        还需要至少两天的采样才能画出走势，点「现在量一次」记下今天。
      </p>
      <svg v-else :width="width" :height="totalHeight" role="img" :aria-label="summary"
        @pointermove="onMove" @pointerleave="onLeave">
        <title>{{ summary }}</title>

        <!-- 主图：占用趋势 -->
        <g class="trend-chart-axis">
          <line v-for="tick in ticks" :key="tick.value" :x1="PAD_LEFT" :y1="tick.y"
            :x2="width - PAD_RIGHT" :y2="tick.y" />
          <text v-for="tick in ticks" :key="'t' + tick.value" :x="PAD_LEFT - 10" :y="tick.y + 4"
            text-anchor="end">{{ size(tick.value) }}</text>
        </g>
        <path class="trend-chart-area" :d="areaPath" />
        <path class="trend-chart-line" :d="linePath" />
        <circle v-for="(segment, index) in segments" :key="'p' + index"
          :cx="segment[segment.length - 1].x" :cy="segment[segment.length - 1].y" r="3" class="trend-chart-dot" />

        <!-- 每日增量 -->
        <line :x1="PAD_LEFT" :y1="barBase" :x2="width - PAD_RIGHT" :y2="barBase" class="trend-chart-base" />
        <rect v-for="bar in bars" :key="'b' + bar.index" :x="bar.x" :y="bar.y" :height="bar.height" rx="1.5"
          :width="Math.max(2, Math.min(10, step * 0.62))" :data-positive="bar.positive || undefined" class="trend-chart-bar" />
        <text :x="PAD_LEFT - 10" :y="barBase - BAR_HEIGHT / 2 + 4" text-anchor="end" class="trend-chart-unit">
          +{{ size(barRange) }}
        </text>
        <text :x="PAD_LEFT - 10" :y="barBase + BAR_HEIGHT / 2" text-anchor="end" class="trend-chart-unit">
          −{{ size(barRange) }}
        </text>

        <!-- 横轴 -->
        <text v-for="label in xLabels" :key="label.text + label.x" :x="label.x" :y="totalHeight - 6"
          :text-anchor="label.x === pointX(0) ? 'start' : label.x > width - 80 ? 'end' : 'middle'"
          :dx="label.x === pointX(0) ? 6 : 0" class="trend-chart-unit">{{ label.text }}</text>

        <!-- 悬停参考线 -->
        <template v-if="tip">
          <line :x1="tip.x" :y1="12" :x2="tip.x" :y2="barBase + BAR_HEIGHT / 2" class="trend-chart-cursor" />
          <circle v-if="tip.y !== null" :cx="tip.x" :cy="tip.y" r="4" class="trend-chart-dot is-active" />
        </template>
      </svg>

      <div v-if="tip" class="trend-chart-tip" :style="tipStyle" aria-hidden="true">
        <span>{{ tip.date }}</span>
        <strong>{{ tip.text }}</strong>
        <small v-if="tip.delta !== null">{{ delta(tip.delta) }} 较前一天</small>
      </div>
    </div>

    <section class="trend-detail-dirs">
      <h3>数据目录 <small>{{ row.paths.length }} 个</small></h3>
      <p v-if="!row.paths.length">这次采样没有记录目录。</p>
      <ul v-else>
        <li v-for="path in row.paths" :key="path">
          <span>{{ path }}</span>
          <button type="button" @click="emit('reveal', path)">定位</button>
        </li>
      </ul>
      <p class="trends-note">
        只测量、不删除。主目录以外的应用数据不计入，外接盘与网络盘也不扫描。
      </p>
    </section>
  </div>
</template>