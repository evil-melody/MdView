<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue'
import type { FileEntry } from '../types'
import { convertLabel, supportedConvertTargets } from '../utils/convert'

/**
 * 「另存为」目标格式浮层（单实例，由 App.vue 统一持有与定位）：
 * 首位候选「同格式」= 换位置，其余为跨格式转换目标。
 *
 * 为什么必须 Teleport 到 body：列表卡片 / 预览面板多为 overflow:hidden，
 * 普通定位浮层会被裁剪（InspireLoom DocFormatConvert 同款踩坑）。
 */

const props = defineProps<{
  entry: FileEntry
  /** 视口坐标（fixed 定位） */
  x: number
  y: number
}>()

const emit = defineEmits<{
  (e: 'pick', target: string): void
  (e: 'close'): void
}>()

const targets = ref<string[]>([])
/** 与源同格式的候选（标签显示「同格式」；后端返回恒小写，比较也按小写） */
const sameExt = ref('')
const loading = ref(true)
const pos = ref({ left: '0px', top: '0px' })

const POP_W = 188

async function load() {
  const ext = (props.entry.ext || '').toLowerCase()
  sameExt.value = ext
  try {
    const picked = await supportedConvertTargets(ext)
    // 同格式（换位置）恒为首位候选，跨格式目标跟后
    targets.value = ext && !picked.includes(ext) ? [ext, ...picked] : picked
  } catch {
    targets.value = []
  } finally {
    loading.value = false
  }
}

function place() {
  const maxLeft = window.innerWidth - POP_W - 8
  const maxTop = window.innerHeight - 260
  pos.value = {
    left: `${Math.max(8, Math.min(props.x, maxLeft))}px`,
    top: `${Math.max(8, Math.min(props.y, maxTop))}px`
  }
}

function onDocPointer(e: MouseEvent) {
  const el = e.target as HTMLElement | null
  if (!el?.closest('.convert-pop')) emit('close')
}

function onKey(e: KeyboardEvent) {
  if (e.key === 'Escape') emit('close')
}

function onScroll() {
  emit('close')
}

let docBindTimer: ReturnType<typeof setTimeout> | undefined

onMounted(async () => {
  place()
  // 触发按钮的同一次 click 仍在冒泡：真实点击的派发发生在空栈任务顶层，
  // 监听器返回后立刻过微任务检查点 → Vue 挂载本组件 → 同步注册的
  // document click 兜底会接住还在爬升的原 click → 秒关（浮层一闪即灭）。
  // 故延后一个宏任务注册，等原 click 派发完毕。
  docBindTimer = setTimeout(() => {
    document.addEventListener('click', onDocPointer)
  })
  document.addEventListener('keydown', onKey)
  window.addEventListener('scroll', onScroll, true)
  window.addEventListener('resize', onScroll)
  await load()
})

onBeforeUnmount(() => {
  if (docBindTimer) clearTimeout(docBindTimer)
  document.removeEventListener('click', onDocPointer)
  document.removeEventListener('keydown', onKey)
  window.removeEventListener('scroll', onScroll, true)
  window.removeEventListener('resize', onScroll)
})
</script>

<template>
  <Teleport to="body">
    <div class="convert-pop" :style="pos">
      <div class="convert-pop-title">
        另存为<span class="convert-pop-src">.{{ entry.ext }}</span>
      </div>
      <div v-if="loading" class="convert-pop-hint">读取候选项中…</div>
      <div v-else-if="!targets.length" class="convert-pop-hint">该格式暂无可转换目标</div>
      <template v-else>
        <button
          v-for="t in targets"
          :key="t"
          class="convert-pop-item"
          :title="t === sameExt ? `另存为（同格式 ${convertLabel(t)}）` : `转换为 ${convertLabel(t)}`"
          @click.stop="emit('pick', t)"
        >
          <span class="convert-pop-label">{{ t === sameExt ? '同格式' : convertLabel(t) }}</span>
          <span class="convert-pop-ext">.{{ t }}</span>
        </button>
      </template>
    </div>
  </Teleport>
</template>

<style src="./ConvertMenu.css"></style>
