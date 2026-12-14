<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { size } from '../shared/format';
import { errorText, invoke, listen, type UnlistenFn } from '../shared/tauri';
import './trends.css';

const props = defineProps<{ active: boolean }>();

interface TrendRow {
  name: string;
  paths: string[];
  bytes: number;
  today: number | null;
  week: number | null;
  month: number | null;
  spark: (number | null)[];
  flagged: boolean;
}

interface TrendAlert {
  name: string;
  growth: number;
  window_days: number;
}

interface TrendReport {
  measured_at: number | null;
  days: number;
  measured_now: boolean;
  rows: TrendRow[];
  alerts: TrendAlert[];
  skipped: number;
  truncated: boolean;
  elapsed_ms: number;
  note: string;
}

type SortField = 'week' | 'today' | 'month' | 'bytes' | 'name';
const sortOptions: [SortField, string][] = [
  ['week', '按 7 天增长'],
  ['today', '按今天增长'],
  ['month', '按 30 天增长'],
  ['bytes', '按当前占用'],
  ['name', '按名称'],
];
/** 表头列与排序字段的对应；表头点击与下拉选择共用同一个排序状态。 */
const columns: [SortField, string][] = [
  ['name', '应用'],
  ['bytes', '占用'],
  ['today', '今天'],
  ['week', '7 天'],
  ['month', '30 天'],
];

const report = ref<TrendReport | null>(null);
const busy = ref(false);
const status = ref('');
const filter = ref('');
const sort = ref<SortField>('week');
const ascending = ref(false);
const expanded = ref<string | null>(null);
const progress = ref('');

const rows = computed(() => {
  const needle = filter.value.trim().toLocaleLowerCase();
  const list = (report.value?.rows ?? []).filter(row =>
    !needle || row.name.toLocaleLowerCase().includes(needle));
  return [...list].sort((left, right) => {
    if (sort.value === 'name') {
      const byName = left.name.localeCompare(right.name, 'zh-CN');
      return (ascending.value ? byName : -byName) || right.bytes - left.bytes;
    }
    const field = sort.value;
    const leftValue = left[field];
    const rightValue = right[field];
    // 空值（没有基准）不管升降序都排在最后，避免它把有数据的行挤到看不见的位置。
    if (leftValue === null || rightValue === null) {
      if (leftValue === null && rightValue === null) return right.bytes - left.bytes;
      return leftValue === null ? 1 : -1;
    }
    return (ascending.value ? leftValue - rightValue : rightValue - leftValue)
      || right.bytes - left.bytes;
  });
});

/** 提示带：命中阈值的应用名与增量，最多列三个。 */
const alertSummary = computed(() => {
  const alerts = report.value?.alerts ?? [];
  if (!alerts.length) return '';
  const names = alerts.slice(0, 3).map(alert => alert.name + ' · ' + delta(alert.growth));
  const rest = alerts.length - names.length;
  const days = alerts[0]?.window_days ?? 7;
  return `${alerts.length} 个应用 ${days} 天增长超过阈值：${names.join('、')}${rest > 0 ? ` 等 ${rest} 个` : ''}`;
});

const total = computed(() => (report.value?.rows ?? []).reduce((sum, row) => sum + row.bytes, 0));
const measuredText = computed(() => {
  const at = report.value?.measured_at;
  if (!at) return '还没有采样';
  const date = new Date(at);
  const day = `${date.getMonth() + 1}-${date.getDate()}`;
  const clock = date.toLocaleTimeString('zh-CN', { hour: '2-digit', minute: '2-digit', hour12: false });
  return `采样于 ${day} ${clock} · 已记录 ${report.value?.days ?? 0} 天`;
});

/** 增量的显示：null 表示没有基准，正数带 +，负数用减号，绝对值按大小选单位。 */
function delta(value: number | null): string {
  if (value === null || !Number.isFinite(value)) return '—';
  if (Math.abs(value) < 512) return '0 B';
  return (value > 0 ? '+' : '−') + size(Math.abs(value));
}

function trendOf(value: number | null): 'up' | 'down' | 'flat' {
  if (value === null) return 'flat';
  if (value > 512) return 'up';
  if (value < -512) return 'down';
  return 'flat';
}

/** 把 30 天序列折成 SVG 折线；缺失日断开，避免用直线把没有数据的日子连起来。 */
function sparkLines(row: TrendRow): string[] {
  const values = row.spark;
  const known = values.filter((value): value is number => value !== null);
  if (known.length < 2) return [];
  const min = Math.min(...known);
  const max = Math.max(...known);
  const span = max - min || 1;
  const width = 96;
  const height = 22;
  const step = width / Math.max(1, values.length - 1);
  const lines: string[] = [];
  let current: string[] = [];
  for (const [index, value] of values.entries()) {
    if (value === null) {
      if (current.length) lines.push(current.join(' '));
      current = [];
      continue;
    }
    const x = index * step;
    const y = 2 + (height - 4) * (1 - (value - min) / span);
    current.push(`${x.toFixed(1)},${y.toFixed(1)}`);
  }
  if (current.length) lines.push(current.join(' '));
  return lines;
}

/** 点表头：同一列切换升降序，换列时按「增量看降序、名称看升序」给默认方向。 */
function sortBy(field: SortField): void {
  ascending.value = sort.value === field ? !ascending.value : field === 'name';
  sort.value = field;
}

function toggle(name: string): void {
  expanded.value = expanded.value === name ? null : name;
}

async function load(): Promise<void> {
  try {
    report.value = await invoke<TrendReport>('app_trends');
    status.value = report.value.note;
  } catch (reason) {
    status.value = errorText(reason);
  }
}

async function measureNow(): Promise<void> {
  if (busy.value) return;
  busy.value = true;
  progress.value = '正在测量应用数据目录…';
  try {
    report.value = await invoke<TrendReport>('measure_app_trends');
    status.value = report.value.truncated
      ? '测量完成，部分目录达到条目上限，数字按已读到的部分计算'
      : '测量完成 · ' + report.value.rows.length + ' 个应用';
  } catch (reason) {
    status.value = errorText(reason);
  } finally {
    busy.value = false;
    progress.value = '';
  }
}

/// 定位用趋势自己的命令：`reveal` 的守卫只认扫描会话里的路径，趋势页的目录永远过不去。
function reveal(path: string): void {
  void invoke('reveal_trend_path', { path }).catch(reason => {
    status.value = '定位失败：' + errorText(reason);
  });
}

let unlisten: UnlistenFn | undefined;
onMounted(async () => {
  unlisten = await listen<{ current: string; bytes: number }>('trends-progress', payload => {
    progress.value = '正在测量 ' + payload.current + ' · ' + size(payload.bytes);
  }).catch(() => undefined);
});

watch(() => props.active, active => {
  if (active && !report.value) void load();
}, { immediate: true });

onBeforeUnmount(() => unlisten?.());
</script>

<template>
  <section v-show="active" id="trends" class="trends" aria-label="应用趋势">
    <header class="trends-header">
      <div>
        <h1>应用趋势</h1>
        <p>按应用数据目录统计占用，比较今天、7 天与 30 天的增量。只测量，不删除。</p>
      </div>
      <div class="trends-actions">
        <span id="trends-measured" class="trends-measured" role="status">{{ measuredText }}</span>
        <button id="trends-measure" class="primary" :disabled="busy" :aria-busy="busy" @click="measureNow">
          {{ busy ? '测量中…' : '现在量一次' }}
        </button>
        <select id="trends-sort" v-model="sort" aria-label="排序方式">
          <option v-for="[value, label] in sortOptions" :key="value" :value="value">{{ label }}</option>
        </select>
      </div>
    </header>

    <p v-if="alertSummary" id="trends-alert" class="trends-alert" role="status">
      <span aria-hidden="true">▲</span> {{ alertSummary }}
    </p>

    <div class="trends-toolbar">
      <input id="trends-search" v-model="filter" type="search" placeholder="搜索应用" aria-label="搜索应用">
      <span id="trends-total" class="trends-total">
        共 {{ report?.rows.length ?? 0 }} 个应用 · {{ size(total) }}
      </span>
      <span v-if="report?.truncated" class="trends-warn">部分目录达到条目上限</span>
    </div>

    <div id="trends-body" class="trends-body">
      <table v-if="rows.length">
        <thead>
          <tr>
            <th v-for="[field, label] in columns" :key="field" scope="col"
              :class="field === 'name' ? 'trends-name' : undefined"
              :aria-sort="sort === field ? (ascending ? 'ascending' : 'descending') : undefined">
              <button type="button" :data-sort="field" @click="sortBy(field)">{{ label }}</button>
            </th>
            <th scope="col" class="trends-spark">30 天走势</th>
          </tr>
        </thead>
        <tbody>
          <template v-for="row in rows" :key="row.name">
            <tr class="trends-row" :class="{ 'is-open': expanded === row.name }" :data-alert="row.flagged || undefined"
              :aria-expanded="expanded === row.name"
              tabindex="0" @click="toggle(row.name)" @keydown.enter.prevent="toggle(row.name)"
              @keydown.space.prevent="toggle(row.name)">
              <td class="trends-name" :title="row.flagged ? '窗口期增长超过阈值' : undefined">
                <span class="trends-caret" aria-hidden="true">{{ expanded === row.name ? '▾' : '▸' }}</span>
                <span v-if="row.flagged" class="trends-flag" aria-hidden="true">▲</span>
                {{ row.name }}
              </td>
              <td class="trends-bytes">{{ size(row.bytes) }}</td>
              <td class="trends-delta" :data-trend="trendOf(row.today)">{{ delta(row.today) }}</td>
              <td class="trends-delta" :data-trend="trendOf(row.week)">{{ delta(row.week) }}</td>
              <td class="trends-delta" :data-trend="trendOf(row.month)">{{ delta(row.month) }}</td>
              <td class="trends-spark">
                <svg viewBox="0 0 96 22" role="img" :aria-label="row.name + ' 最近 30 天占用走势'">
                  <polyline v-for="(line, index) in sparkLines(row)" :key="index" :points="line"
                    fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"
                    stroke-linejoin="round" />
                </svg>
              </td>
            </tr>
            <tr v-if="expanded === row.name" class="trends-detail">
              <td colspan="6">
                <p v-if="!row.paths.length">这次采样没有记录目录。</p>
                <ul v-else>
                  <li v-for="path in row.paths" :key="path">
                    <span>{{ path }}</span>
                    <button type="button" @click.stop="reveal(path)">定位</button>
                  </li>
                </ul>
                <p class="trends-note">
                  只测量、不删除。主目录以外的应用数据不计入，外接盘与网络盘也不扫描。
                  <template v-if="row.month === null && report && report.days < 2">再采几天才有 7 天与 30 天增量。</template>
                </p>
              </td>
            </tr>
          </template>
        </tbody>
      </table>
      <div v-else class="trends-empty">
        <p v-if="!report">正在读取采样记录…</p>
        <p v-else-if="filter.trim()">没有匹配的应用。</p>
        <p v-else>还没有采样记录。</p>
        <button v-if="report && !filter.trim()" class="primary" :disabled="busy" @click="measureNow">
          {{ busy ? '测量中…' : '现在量一次' }}
        </button>
      </div>
    </div>

    <footer class="trends-footer">
      <span id="trends-status" role="status">{{ progress || status }}</span>
      <span v-if="report?.measured_now" class="trends-elapsed">本次测量用时 {{ report.elapsed_ms }} ms</span>
    </footer>
  </section>
</template>