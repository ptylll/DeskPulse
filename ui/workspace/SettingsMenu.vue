<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue';

defineProps<{ updateVersion: string }>();
type SettingsAction = 'update' | 'theme' | 'capture' | 'settings';
const emit = defineEmits<(action: SettingsAction) => void>();

const root = ref<HTMLElement>();
const trigger = ref<HTMLButtonElement>();
const expanded = ref(false);

function select(action: SettingsAction): void {
  expanded.value = false;
  trigger.value?.focus();
  emit(action);
}

function onEscape(event: KeyboardEvent): void {
  if (!expanded.value) return;
  event.preventDefault();
  event.stopPropagation();
  expanded.value = false;
  trigger.value?.focus();
}

function closeOutside(target: EventTarget | null): void {
  if (expanded.value && target instanceof Node && !root.value?.contains(target)) {
    expanded.value = false;
  }
}

const onPointerDown = (event: PointerEvent) => closeOutside(event.target);
onMounted(() => document.addEventListener('pointerdown', onPointerDown));
onBeforeUnmount(() => document.removeEventListener('pointerdown', onPointerDown));
</script>

<template>
  <div ref="root" class="settings-menu" @keydown.esc="onEscape" @focusout="closeOutside($event.relatedTarget)">
    <button ref="trigger" type="button" class="settings-trigger" :aria-expanded="expanded"
      aria-controls="workspace-settings-menu" @click="expanded = !expanded">
      设置<span class="chevron" aria-hidden="true"></span>
    </button>
    <div v-show="expanded" id="workspace-settings-menu" class="settings-actions" role="group" aria-label="设置操作">
      <button type="button" aria-haspopup="dialog" @click="select('update')">
        更新…<small v-if="updateVersion">v{{ updateVersion }} 可用</small>
      </button>
      <button type="button" aria-haspopup="dialog" @click="select('theme')">主题…</button>
      <button type="button" @click="select('capture')">截图</button>
      <button type="button" aria-haspopup="dialog" @click="select('settings')">截图设置…</button>
    </div>
  </div>
</template>

<style scoped>
.settings-menu { position: relative; }
.settings-trigger[aria-expanded="true"] { background: var(--selected); }
.chevron {
  width: .45em; height: .45em; margin: -.2em .15em 0 .1em;
  border-inline-end: 1px solid currentColor; border-block-end: 1px solid currentColor;
  transform: rotate(45deg);
}
.settings-actions {
  position: absolute; z-index: 5; inset-block-start: calc(100% + 6px); inset-inline-end: 0;
  display: grid; gap: 2px; min-width: 164px; padding: 5px;
  border: 1px solid var(--line); border-radius: var(--control-radius);
  background: var(--panel); box-shadow: 0 8px 24px #0003;
}
.settings-actions button {
  justify-content: space-between; min-height: var(--control-h);
  padding-inline: var(--control-pad-x-sm); border-color: transparent; background: transparent;
  text-align: start;
}
.settings-actions button:hover, .settings-actions button:focus-visible { background: var(--selected); }
.settings-actions small { color: var(--accent); font-size: var(--text-xs); }
@media (max-width: 880px) {
  .settings-trigger { padding-inline: var(--control-pad-x-sm); }
}
</style>
