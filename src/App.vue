<script setup lang="ts">
import { computed, onMounted, onBeforeUnmount, ref, watch } from 'vue'
import { open, save } from '@tauri-apps/plugin-dialog'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { invoke, convertFileSrc } from '@tauri-apps/api/core'
import { state, bumpTree, type OpenTab } from './store'
import { resolveProfile } from './ai'
import { loadConfig, saveConfig, scanDirectory, indexRoot, deletePath, renamePath, searchFiles, readText, writeText, readFileBytes, writeFileBytes, readOfficeMd, aiChatStream, summarizeFiles, loadSummaries, clearSummaries, removeImageRecords, localizeHtmlFile, fileFingerprint } from './api'
import type { FileEntry, AppConfig, NewFileType } from './types'
import type { PageKey } from './store'
import { KIND_LABEL } from './types'
import Sidebar from './components/Sidebar.vue'
import FileBrowser from './components/FileBrowser.vue'
import PreviewPane from './components/PreviewPane.vue'
import SettingsDialog from './components/SettingsDialog.vue'
import LibraryDialog from './components/LibraryDialog.vue'
import NewFileDialog from './components/NewFileDialog.vue'
import ImportArticleDialog from './components/ImportArticleDialog.vue'
import HomePage from './components/HomePage.vue'
import HelpPage from './components/HelpPage.vue'
import SimilarImages from './components/SimilarImages.vue'
import ConfirmDialog from './components/ConfirmDialog.vue'
import AiDrawer from './components/AiDrawer.vue'
import ConvertMenu from './components/ConvertMenu.vue'
import { parseMarkdown, type MarkdownHeading } from './utils/markdown'
import { clearLocalizeCache } from './utils/localize'
import { buildViewer, viewerTypeFor, officeEditable } from './utils/viewer'
import { convertFileFormat, convertLabel } from './utils/convert'
import { exportMarkdownPdf } from './utils/exportPdf'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import { revealItemInDir } from '@tauri-apps/plugin-opener'

const { content, headings, dirty, activeTab } = tabBindings()
const activeViewer = computed(() => activeTab.value?.viewer ?? null)
/** 当前页签文件所在目录（md/html 相对图片引用解析用） */
const activeBaseDir = computed<string | null>(() => {
  const p = activeTab.value?.entry.path
  if (!p) return null
  const i = p.lastIndexOf('/')
  return i > 0 ? p.slice(0, i) : null
})
const showSettings = ref(false)
/** PreviewPane 实例引用：office 保存时调 saveOffice() 取编辑后的 OOXML 字节 */
const paneRef = ref<any>(null)
const showLibDialog = ref(false)
/** 新建文件弹窗：默认落当前打开目录，可在弹窗内改到别处 */
const showNewFile = ref(false)
const newFileDir = ref('')
/** 刚创建的文件路径：PreviewPane 命中后直接进「编辑」页签 */
const justCreatedPath = ref<string | null>(null)
/** 链接导入弹窗：默认落当前打开目录，可在弹窗内改到别处 */
const showImport = ref(false)
const importDir = ref('')
const toast = ref('')
// AI 浮窗状态（全局：FAB + 流式输出）
const aiOpen = ref(false)
const aiResult = ref('')
const aiBusy = ref(false)
const aiTitle = ref('AI 助手')
const aiReqId = ref('')
const sidebarCollapsed = ref(false)
const sidebarWidth = ref(252)
const pendingDelete = ref<FileEntry | null>(null)
const deleting = ref(false)
/** 待确认的关闭集合：单个关闭也按长度 1 的数组处理，批量共用同一确认弹窗 */
const pendingClosePaths = ref<string[]>([])
const theme = ref<'dark' | 'light'>(
  (localStorage.getItem('mdview-theme') as 'dark' | 'light') || 'dark'
)

function applyTheme(t: 'dark' | 'light') {
  document.documentElement.dataset.theme = t
}

function toggleTheme() {
  theme.value = theme.value === 'dark' ? 'light' : 'dark'
  localStorage.setItem('mdview-theme', theme.value)
  applyTheme(theme.value)
}
let toastTimer: ReturnType<typeof setTimeout> | null = null

function showToast(msg: string) {
  toast.value = msg
  if (toastTimer) clearTimeout(toastTimer)
  toastTimer = setTimeout(() => (toast.value = ''), 2600)
}

const pageTitle = computed(() => {
  switch (state.page) {
    case 'home':
      return '首页'
    case 'files':
      return '全部文件'
    case 'recent':
      return '最近更新'
    case 'category':
      return `${KIND_LABEL[state.categoryKind] || state.categoryKind}`
    case 'similar':
      return '相似图片'
    case 'help':
      return '帮助文档'
  }
})

const flatEntries = computed(() => {
  if (state.page === 'recent') {
    return [...state.indexEntries]
      .sort((a, b) => (a.modified < b.modified ? 1 : -1))
      .slice(0, 200)
  }
  if (state.page === 'category') {
    return state.indexEntries.filter((e) => e.kind === state.categoryKind)
  }
  return state.searchResults
})

const showingFlat = computed(() =>
  state.page === 'recent' || state.page === 'category' || state.searchResults.length > 0
)

const currentParent = computed(() => {
  const cleaned = state.currentDir.replace(/[/\\]$/, '')
  const i = cleaned.lastIndexOf('/')
  const j = cleaned.lastIndexOf('\\')
  const k = Math.max(i, j)
  return k > 0 ? cleaned.slice(0, k) : cleaned
})

function kindFromPath(p: string): string {
  const ext = (p.split('.').pop() || '').toLowerCase()
  const map: Record<string, string> = {
    md: 'markdown', markdown: 'markdown', mdx: 'markdown',
    txt: 'text', text: 'text',
    json: 'config', yaml: 'config', yml: 'config', toml: 'config', ini: 'config',
    png: 'image', jpg: 'image', jpeg: 'image', gif: 'image', webp: 'image', svg: 'image',
    bmp: 'image', ico: 'image', avif: 'image', heic: 'image',
    pdf: 'document', doc: 'document', docx: 'document',
    xlsx: 'document', xls: 'document', xlsm: 'document', csv: 'document', tsv: 'document',
    pptx: 'slide', ppt: 'slide',
    mp3: 'audio', wav: 'audio', m4a: 'audio', flac: 'audio', ogg: 'audio', aac: 'audio',
    mp4: 'video', mov: 'video', webm: 'video', m4v: 'video',
    zip: 'archive', tar: 'archive', gz: 'archive', '7z': 'archive', rar: 'archive'
  }
  if (map[ext]) return map[ext]
  return 'code'
}

/** 打开一组外部传入路径（系统文件关联 / Finder 拖入） */
// 冷启动缓冲 + open-file 事件可能双投递同一批路径；串行排队让第二次
// openTab 命中"已存在页签"分支，避免并发竞态产生重复页签
let openExternalQueue: Promise<void> = Promise.resolve()
function openExternalPaths(paths: string[]) {
  openExternalQueue = openExternalQueue.then(() => doOpenExternalPaths(paths))
  return openExternalQueue
}

async function doOpenExternalPaths(paths: string[]) {
  for (const p of paths) {
    if (!p) continue
    const name = p.split('/').pop() || p
    await openTab({
      name,
      path: p,
      is_dir: false,
      ext: (name.split('.').pop() || '').toLowerCase(),
      size: 0,
      modified: '',
      kind: kindFromPath(p)
    })
  }
}

async function init() {
  applyTheme(theme.value)
  state.config = await loadConfig()
  if (state.config.scan_roots.length) {
    await openDir(state.config.scan_roots[0])
    await rebuildIndex(false)
  }
  // 先注册 open-file 监听器，再取冷启动缓冲，避免事件竞态
  await listen<string[]>('open-file', async (ev) => {
    await openExternalPaths(ev.payload || [])
  })
  // 冷启动（窗口尚未就绪）被系统文件关联触发的打开请求由 Rust 缓存，此处取走
  try {
    const pending = (await invoke('take_pending_opens')) as string[]
    if (Array.isArray(pending) && pending.length) await openExternalPaths(pending)
  } catch {
    /* 非冷启动或取缓冲失败则忽略 */
  }
  // Finder 拖拽 md 文件进窗口 → 页签打开
  await getCurrentWebview().onDragDropEvent(async (ev) => {
    if (ev.payload.type !== 'drop') return
    const paths = ev.payload.paths || []
    const openable = paths.filter((p) =>
      [
        'md', 'markdown', 'mdx', 'txt', 'json', 'yaml', 'yml', 'toml',
        'png', 'jpg', 'jpeg', 'gif', 'webp', 'svg', 'bmp', 'avif', 'heic',
        'pdf', 'docx', 'xlsx', 'xls', 'xlsm', 'csv', 'tsv', 'pptx'
      ].includes((p.split('.').pop() || '').toLowerCase())
    )
    if (!openable.length) {
      showToast('仅支持拖入文档 / 图片 / 表格等可预览文件')
      return
    }
    for (const p of openable) {
      const name = p.split('/').pop() || p
      await openTab({
        name,
        path: p,
        is_dir: false,
        ext: (name.split('.').pop() || '').toLowerCase(),
        size: 0,
        modified: '',
        kind: kindFromPath(p)
      })
    }
  })
}

async function openDir(path: string) {
  if (!path) return
  state.busy = true
  try {
    state.currentDir = path
    state.entries = await scanDirectory(path)
    state.searchResults = []
  } catch (e) {
    showToast(String(e))
  } finally {
    state.busy = false
  }
}

async function rebuildIndex(notify = true) {
  if (!state.config.scan_roots.length) {
    showToast('请先在设置中添加资料库文件夹')
    return
  }
  state.indexing = true
  try {
    const all: FileEntry[] = []
    const seen = new Set<string>()
    for (const root of state.config.scan_roots) {
      try {
        for (const e of await indexRoot(root)) {
          if (!seen.has(e.path)) {
            seen.add(e.path)
            all.push(e)
          }
        }
      } catch (e) {
        console.warn('索引失败:', root, e)
      }
    }
    state.indexEntries = all
    if (notify) showToast(`索引完成：${all.length} 个文件`)
  } catch (e) {
    showToast(String(e))
  } finally {
    state.indexing = false
  }
}

async function addRoot() {
  const sel = await open({ directory: true, multiple: false })
  if (typeof sel !== 'string' || !sel) return
  if (state.config.scan_roots.includes(sel)) {
    showToast('该资料库已存在')
    await openDir(sel)
    return
  }
  state.config.scan_roots.push(sel)
  await saveConfig(state.config)
  showToast('已添加资料库: ' + sel.split('/').filter(Boolean).pop())
  await openDir(sel)
  await rebuildIndex(false)
}

/** 资料库管理弹窗保存：写配置 + 重建索引 + 当前目录被移除时回落到第一个资料库 */
async function onLibSaved(c: AppConfig) {
  state.config = c
  await saveConfig(c)
  if (c.scan_roots.length) {
    const currentAlive = c.scan_roots.some((r) => state.currentDir.startsWith(r))
    if (!currentAlive) await openDir(c.scan_roots[0])
    await rebuildIndex(false)
    showToast('资料库已更新')
  } else {
    state.entries = []
    state.indexEntries = []
    state.currentDir = ''
    showToast('资料库已清空')
  }
}

/** 主面板「移除资料库」：仅从配置注销（不删文件夹），与资料库管理弹窗语义一致 */
async function onRemoveRoot(root: string) {
  state.config.scan_roots = state.config.scan_roots.filter((r) => r !== root)
  await saveConfig(state.config)
  if (state.config.scan_roots.length) {
    const currentAlive = state.config.scan_roots.some((r) => state.currentDir.startsWith(r))
    if (!currentAlive) await openDir(state.config.scan_roots[0])
    await rebuildIndex(false)
    showToast('已移除资料库: ' + root.split('/').filter(Boolean).pop())
  } else {
    state.entries = []
    state.indexEntries = []
    state.currentDir = ''
    showToast('资料库已清空')
  }
}

/** 移除前的二次确认（与删除走同一 ConfirmDialog 模式，避免误点） */
const pendingRemoveRoot = ref<string | null>(null)
function requestRemoveRoot(root: string) {
  pendingRemoveRoot.value = root
}
async function confirmRemoveRoot() {
  const root = pendingRemoveRoot.value
  pendingRemoveRoot.value = null
  if (root) await onRemoveRoot(root)
}

async function onLibOpenRoot(root: string) {
  showLibDialog.value = false
  await openRoot(root)
}

async function pickFolder() {
  const sel = await open({ directory: true, multiple: false })
  if (typeof sel === 'string' && sel) {
    if (!state.config.scan_roots.includes(sel)) {
      state.config.scan_roots.push(sel)
      await saveConfig(state.config)
    }
    await openDir(sel)
    await rebuildIndex()
  }
}

/** 边缘把手：拖动改侧栏宽度；未拖动则视为点击 → 收起侧栏 */
function startResize(e: MouseEvent) {
  const startX = e.clientX
  const startW = sidebarWidth.value
  const min = 180
  const max = 420
  let moved = 0

  function onMove(ev: MouseEvent) {
    const dx = ev.clientX - startX
    moved = Math.abs(dx)
    sidebarWidth.value = Math.min(max, Math.max(min, startW + dx))
  }

  function onUp() {
    document.removeEventListener('mousemove', onMove)
    document.removeEventListener('mouseup', onUp)
    document.body.classList.remove('resizing')
    if (moved < 4) sidebarCollapsed.value = true
  }

  document.body.classList.add('resizing')
  document.addEventListener('mousemove', onMove)
  document.addEventListener('mouseup', onUp)
}

function navigate(page: PageKey, kind?: string) {
  state.page = page
  state.searchResults = []
  if (kind !== undefined) state.categoryKind = kind
  // 正在预览文档时点导航/分类：退出预览切回文件列表（页签保留，重新点文件即恢复）
  if (page !== 'home' && page !== 'help') state.selected = null
  if (page === 'files' && state.currentDir) openDir(state.currentDir)
}

async function onSelect(entry: FileEntry) {
  if (entry.is_dir) {
    state.page = 'files'
    await openDir(entry.path)
    return
  }
  state.page = 'files'
  // 全类型统一走 openTab：内部按 viewerTypeFor 分流（文本 / 图片 / office / 媒体）
  await openTab(entry)
}

async function onRename(entry: FileEntry, newName: string) {
  const np = await renamePath(entry.path, newName)
  bumpTree()
  if (state.page === 'files' || state.page === 'category') {
    await openDir(state.currentDir)
    await rebuildIndex(false)
  }
  if (state.selected?.path === entry.path) {
    state.selected = { ...entry, path: np, name: newName }
  }
}

/** 摘要缓存里有、但当前索引里没有的文件：兜底造一个最小 FileEntry，保证可点击打开 */
function entryFromPath(p: string): FileEntry {
  const name = p.split(/[/\\]/).pop() || p
  const ext = name.includes('.') ? name.slice(name.lastIndexOf('.') + 1) : ''
  return { name, path: p, is_dir: false, ext, size: 0, modified: '', kind: 'other' }
}

async function doSearch() {
  if (!state.searchQuery.trim()) {
    state.searchResults = []
    return
  }
  const roots = state.config.scan_roots.length ? state.config.scan_roots : [state.currentDir]
  if (!roots[0]) return
  state.searching = true
  try {
    const all: FileEntry[] = []
    const seen = new Set<string>()
    for (const root of roots) {
      try {
        for (const e of await searchFiles(root, state.searchQuery.trim(), true)) {
          if (!seen.has(e.path)) {
            seen.add(e.path)
            all.push(e)
          }
        }
      } catch (e) {
        console.warn('搜索失败:', root, e)
      }
    }
    // 摘要命中：文件名/正文没中、但 AI 摘要命中语义关键词的文件也纳入结果
    const q = state.searchQuery.trim().toLowerCase()
    const seenPath = new Set(all.map((e) => e.path))
    for (const [p, rec] of Object.entries(state.summaries)) {
      if (seenPath.has(p)) continue
      if (!rec.summary.toLowerCase().includes(q)) continue
      const known =
        state.indexEntries.find((e) => e.path === p) ??
        state.entries.find((e) => e.path === p)
      all.push(known ?? entryFromPath(p))
      seenPath.add(p)
    }
    state.searchResults = all
    if (state.page !== 'files') state.page = 'files'
    showToast(`搜索完成：${all.length} 项命中`)
  } finally {
    state.searching = false
  }
}

async function openRoot(root: string) {
  state.page = 'files'
  state.searchResults = []
  await openDir(root)
}

async function openSingleFile() {
  const sel = await open({
    multiple: false,
    filters: [
      { name: 'Markdown / 文本', extensions: ['md', 'markdown', 'mdx', 'txt', 'json', 'yaml', 'yml', 'toml'] }
    ]
  })
  if (typeof sel !== 'string' || !sel) return
  const name = sel.split('/').pop() || sel
  await openTab({
    name,
    path: sel,
    is_dir: false,
    ext: (name.split('.').pop() || '').toLowerCase(),
    size: 0,
    modified: '',
    kind: kindFromPath(sel)
  })
}

/** 新建文件入口：默认目标目录 = 当前打开目录，无则回落首个资料库 */
function openNewFile() {
  const dir = state.currentDir || state.config.scan_roots[0] || ''
  if (!dir) {
    showToast('请先添加资料库目录')
    return
  }
  newFileDir.value = dir
  showNewFile.value = true
}

async function createNewFile(p: { type: NewFileType; name: string; dir: string }) {
  const fileName = `${p.name}.${p.type.ext}`
  const dir = p.dir.replace(/[/\\]+$/, '')
  const path = `${dir}/${fileName}`
  let size = p.type.template.length
  try {
    const siblings = await scanDirectory(dir)
    // 大小写不敏感比较：macOS/Windows 文件系统下 readme.md 会覆盖 README.md
    const lower = fileName.toLowerCase()
    if (siblings.some((e) => e.name.toLowerCase() === lower)) {
      showToast(`「${fileName}」已存在，换个名字`)
      return
    }
    if (p.type.binary) {
      // Office 三件套：空白 OOXML 由内核生成器产出（动态 import，不进主包）
      const { blankOfficeBytes } = await import('./office/core/blank')
      const bytes = await blankOfficeBytes(p.type.binary)
      await writeFileBytes(path, bytes)
      size = bytes.length
    } else {
      await writeText(path, p.type.template)
    }
  } catch (e) {
    showToast('创建失败: ' + String(e))
    return
  }
  showNewFile.value = false
  state.page = 'files'
  state.searchResults = []
  bumpTree()
  await openDir(dir)
  await rebuildIndex(false)
  const entry: FileEntry = {
    name: fileName,
    path,
    is_dir: false,
    ext: p.type.ext,
    size: p.type.template.length,
    modified: '',
    kind: kindFromPath(path)
  }
  justCreatedPath.value = path
  await openTab(entry)
  showToast('已创建: ' + fileName)
}

/** 链接导入入口：默认目标目录 = 当前打开目录，无则回落首个资料库 */
function openImportArticle() {
  const dir = state.currentDir || state.config.scan_roots[0] || ''
  if (!dir) {
    showToast('请先添加资料库目录')
    return
  }
  importDir.value = dir
  showImport.value = true
}

/**
 * 导入完成（弹窗内已 invoke 成功）：切文件页 → 刷新树/列表/索引 →
 * 产物打开为新页签。html 文件 kindFromPath 落 'code'，viewerTypeFor 为 null，
 * 走文本编辑器，符合预期。
 */
async function handleImport(res: { path: string; title: string; dir?: string }) {
  showImport.value = false
  state.page = 'files'
  state.searchResults = []
  bumpTree()
  const dir = res.dir || res.path.slice(0, res.path.lastIndexOf('/'))
  if (dir) await openDir(dir)
  await rebuildIndex(false)
  const name = res.path.split('/').pop() || res.path
  const ext = (name.split('.').pop() || '').toLowerCase()
  const entry: FileEntry = {
    name,
    path: res.path,
    is_dir: false,
    ext,
    size: 0,
    modified: '',
    kind: kindFromPath(res.path)
  }
  await openTab(entry)
  showToast('已导入: ' + res.title)
}

// ---- 另存为（同格式换位置 + 跨格式转换的唯一入口；pdf 跨格式走前端所见即所得导出） ----
const convertMenu = ref<{ entry: FileEntry; x: number; y: number } | null>(null)
const converting = ref(false)

/** 预览页头按钮入口：浮层挂在按钮下方 */
function saveAsFromPane(ev: MouseEvent) {
  if (!state.selected) return
  const rect = (ev.currentTarget as HTMLElement | null)?.getBoundingClientRect()
  if (rect) convertMenu.value = { entry: state.selected, x: rect.left - 88, y: rect.bottom + 6 }
  else convertMenu.value = { entry: state.selected, x: ev.clientX, y: ev.clientY }
}

/** 右键菜单入口：沿用菜单自身坐标（略微内缩，避免与菜单重叠） */
function openConvertMenuAt(entry: FileEntry, x: number, y: number) {
  convertMenu.value = { entry, x: x + 8, y: y + 6 }
}

/** 同格式换位置：文本页签带未保存改动落新路径；其余（未开页签 / office / 二进制）字节拷贝盘上文件 */
async function saveAsSameFormat(entry: FileEntry) {
  const ext = (entry.ext || '').toLowerCase()
  const t = state.tabs.find((x) => x.entry.path === entry.path)
  const target = await save({
    defaultPath: entry.name,
    filters: ext ? [{ name: ext.toUpperCase(), extensions: [ext] }] : []
  })
  if (typeof target !== 'string' || !target) return
  // ponytail: office 引擎内未保存的编辑不在 t.content 里，拷贝的是盘上版本；升级路径 = 先 saveOffice 再拷
  const TEXT_KINDS = ['markdown', 'text', 'config', 'code', 'other']
  const isTextTab = !!t && !t.stream && TEXT_KINDS.includes(t.entry.kind)
  try {
    if (isTextTab) await writeText(target, t.content)
    else await writeFileBytes(target, new Uint8Array(await readFileBytes(entry.path)))
  } catch (e) {
    showToast('另存为失败: ' + String(e))
    return
  }
  const name = target.split('/').pop() || target
  bumpTree()
  const dir = target.slice(0, target.lastIndexOf('/'))
  if (dir && dir === state.currentDir) await openDir(dir)
  await rebuildIndex(false)
  if (isTextTab) {
    t.entry = {
      ...t.entry,
      name,
      path: target,
      ext: (name.split('.').pop() || '').toLowerCase(),
      kind: kindFromPath(target)
    }
    state.activeTabPath = target
    state.selected = t.entry
    t.dirty = false
  } else {
    await openConverted(target)
  }
  showToast('已另存为: ' + name)
}

async function pickConvertTarget(target: string) {
  const job = convertMenu.value
  convertMenu.value = null
  if (!job || converting.value) return
  const ext = (job.entry.ext || '').toLowerCase()
  if (target.toLowerCase() === ext) {
    await saveAsSameFormat(job.entry)
    return
  }
  converting.value = true
  try {
    // pdf 走前端所见即所得导出（内部自弹保存框）；其余统一「选格式 → 选保存路径 → 转换」
    const outPath =
      target === 'pdf'
        ? await exportPdfFor(job.entry)
        : await convertSaveAsTo(job.entry, target)
    if (!outPath) return
    showToast(`已转换: ${outPath.split('/').pop()}`)
    bumpTree()
    if (state.currentDir) await openDir(state.currentDir)
    await rebuildIndex(false)
    await openConverted(outPath)
  } catch (e) {
    showToast('转换失败: ' + String(e))
  } finally {
    converting.value = false
  }
}

/** 选保存位置后调后端转换写所选路径 */
async function convertSaveAsTo(entry: FileEntry, target: string): Promise<string> {
  const stem = entry.name.replace(/\.[^./]*$/, '')
  const chosen = await save({
    defaultPath: `${stem}.${target}`,
    filters: [{ name: convertLabel(target), extensions: [target] }]
  })
  if (typeof chosen !== 'string' || !chosen) return ''
  // 跨格式转换读的是盘上文件：用户选定目标位置后再把未保存改动落回源路径（取消则源文件不动）
  const t = state.tabs.find((x) => x.entry.path === entry.path)
  if (t?.dirty && t.content != null) {
    await writeText(entry.path, t.content)
    t.dirty = false
  }
  const res = await convertFileFormat(entry.path, target, chosen)
  return res.output_path
}

/** pdf 目标：后端不生成 PDF（无渲染引擎），改由前端按预览样式栅格化导出 */
async function exportPdfFor(entry: FileEntry): Promise<string | null> {
  const md = await mdSourceFor(entry)
  if (md == null) throw new Error('PDF 导出仅支持 Markdown 文档')
  const dir = entry.path.slice(0, entry.path.lastIndexOf('/'))
  const stem = entry.name.replace(/\.[^./]*$/, '')
  return exportMarkdownPdf({ md, baseDir: dir, defaultName: `${stem}.pdf` })
}

/** 取 Markdown 源：优先用页签内当前内容（含未保存改动），否则读盘 */
async function mdSourceFor(entry: FileEntry): Promise<string | null> {
  const ext = (entry.ext || '').toLowerCase()
  if (ext !== 'md' && ext !== 'markdown') return null
  const t = state.tabs.find((x) => x.entry.path === entry.path)
  if (t?.stream) return null
  if (t) return t.content
  return readText(entry.path)
}

/** 转换产物落盘后直接打开为新页签（文本走编辑器，二进制走对应预览） */
async function openConverted(path: string) {
  // 优先复用重扫后的索引条目（带真实 size / modified），避免手工造半成品 entry
  const known =
    state.indexEntries.find((x) => x.path === path) ||
    state.entries.find((x) => x.path === path)
  if (known) {
    await openTab(known)
    return
  }
  const name = path.split('/').pop() || path
  await openTab({
    name,
    path,
    is_dir: false,
    ext: (name.split('.').pop() || '').toLowerCase(),
    size: 0,
    modified: '',
    kind: kindFromPath(path)
  })
}

/** 手动刷新：左侧树 + 右侧列表 + 索引一起重扫（覆盖在应用外改动文件的场景） */
async function refreshAll() {
  bumpTree()
  if (state.currentDir) await openDir(state.currentDir)
  await rebuildIndex(false)
  showToast('已刷新')
}

// ── 文档刷新（手动 ↻ 按钮与轮询自动刷新共用同一刷新主体） ──────────────────

/** 刷新进行中锁：手动刷新 / 轮询自动刷新共用，避免并发重入 */
let refreshing = false

/**
 * html 类页签本地化：Rust 读文件 → 下载远端资源 → 把【本地引用】内联为 data: URI
 * （图片/音视频/PDF 读盘后以 base64 直嵌 HTML）→ 返回完整 HTML（res.html）。
 * 前端以 srcdoc 同源渲染，图片显示效果与 Chrome 打开本地文件一致，且可直接 Ctrl+F 查找。
 * 同时写同目录临时文件 `<stem>.localized.html`（res.tempPath）作为回退源。
 */
async function localizeTabHtml(t: OpenTab) {
  t.htmlLocalizing = true
  try {
    const res = await localizeHtmlFile(t.entry.path)
    t.htmlContent = res.html
    if (res.tempPath) t.htmlSrc = convertFileSrc(res.tempPath)
  } catch (e) {
    showToast('HTML 资源本地化失败: ' + String(e))
  } finally {
    t.htmlLocalizing = false
  }
}

/** 取磁盘指纹写回页签（打开 / 保存 / 刷新后调用，供轮询比对） */
async function updateFingerprint(t: OpenTab) {
  try {
    t.fingerprint = await fileFingerprint(t.entry.path)
  } catch {
    t.fingerprint = null
  }
}

/** MdPreview 本地化进行中 → 回写页签状态（head loading 条的唯一数据源） */
function onMdLocalizing(v: boolean) {
  const t = activeTab.value
  if (t) t.localizing = v
}

/** 刷新时页签有未保存修改：先确认丢弃（与关闭页签同一 ConfirmDialog 模式） */
const pendingRefresh = ref(false)

function confirmRefreshDiscard() {
  pendingRefresh.value = false
  const t = activeTab.value
  if (t) void doRefreshDoc(t)
}

/** 手动刷新（PreviewPane ↻ 按钮）：脏页签先确认丢弃，再走刷新主体 */
function onRefreshDoc() {
  const t = activeTab.value
  if (!t) return
  if (t.dirty) {
    pendingRefresh.value = true
    return
  }
  void doRefreshDoc(t)
}

/**
 * 刷新主体：重新从磁盘载入当前页签（手动 / 轮询自动共用）。
 * - 文本类：重读内容 + 清 MdPreview 本地化缓存使远端资源重新本地化
 * - html：重建本地化临时文件并击穿 iframe 缓存（临时路径可能不变，靠时间戳强制重载）
 * - viewer 类（图片/pdf/音视频）：重建 viewer；office 枢纽 md 一并重读
 * - 完成后同步指纹，轮询才不会把这次刷新判成新的外部变更
 */
async function doRefreshDoc(t: OpenTab, auto = false) {
  if (refreshing) return
  refreshing = true
  try {
    const ext = (t.entry.ext || '').toLowerCase()
    if (['html', 'htm'].includes(ext)) {
      // 源码一并重读并清脏：与确认弹窗承诺的「刷新将丢弃未保存修改」一致
      t.content = await readText(t.entry.path)
      t.dirty = false
      // 重跑本地化：重新把资源内联为 data: 并写回 htmlContent，srcdoc 随之重载
      await localizeTabHtml(t)
    } else if (viewerTypeFor(t.entry)) {
      t.viewer = await buildViewer(t.entry)
      // 常驻实例刷新必须击穿缓存重新读盘，否则磁盘改动不生效
      if (officeEditable(t.entry)) t.officeRev = (t.officeRev ?? 0) + 1
      if (ext === 'pdf') t.pdfRev = (t.pdfRev ?? 0) + 1
      // office 枢纽内容（md）/ csv 原文一并重读，保持编辑态与磁盘一致
      // csv/tsv 走表格引擎，不经 md 枢纽，仍读原文
      if (officeEditable(t.entry) && !['csv', 'tsv'].includes(ext) && !t.viewer.error) {
        try {
          const md = await readOfficeMd(t.entry.path)
          if (md.length <= MAX_PREVIEW_CHARS) t.content = md
        } catch {
          /* md 重读失败则仅刷新预览 */
        }
      } else if (['csv', 'tsv'].includes(ext)) {
        try {
          t.content = await readText(t.entry.path)
        } catch {
          /* 读取失败则仅刷新预览 */
        }
      }
      t.dirty = false
    } else if (t.stream) {
      // 流式页签不重读全文：自增 rev 让编辑器从头分片重读，指纹随即同步
      t.streamRev = (t.streamRev ?? 0) + 1
      t.dirty = false
    } else {
      const text = await readText(t.entry.path)
      if (text.length > MAX_PREVIEW_CHARS) {
        // 外部把文件改到超大：转为流式页签，避免把全文塞进 content
        t.content = ''
        t.stream = true
        t.streamRev = (t.streamRev ?? 0) + 1
      } else {
        t.content = text
      }
      t.dirty = false
      clearLocalizeCache(t.entry.path)
    }
    t.externalChanged = false
    await updateFingerprint(t)
    showToast(auto ? '文件已变更，已自动刷新' : '已刷新')
  } catch (e) {
    showToast('刷新失败: ' + String(e))
  } finally {
    refreshing = false
  }
}

/** 编辑器粘贴截图落盘后：新图片进索引与树 */
async function onImageSaved() {
  bumpTree()
  await rebuildIndex(false)
}

function requestDelete(entry: FileEntry) {
  pendingDelete.value = entry
}

/** 相似图片页：点缩略图定位并打开该文件（合成最小 FileEntry 复用既有打开链路） */
async function onSimilarOpen(path: string) {
  const known =
    state.indexEntries.find((e) => e.path === path) ??
    state.entries.find((e) => e.path === path)
  await onSelect(known ?? entryFromPath(path))
}

/** 相似图片页：删除单张（走统一确认弹窗，删后重算分组与索引计数） */
function onSimilarDelete(path: string) {
  const known =
    state.indexEntries.find((e) => e.path === path) ??
    state.entries.find((e) => e.path === path)
  requestDelete(known ?? entryFromPath(path))
}

async function confirmDelete() {
  const entry = pendingDelete.value
  if (!entry) return
  deleting.value = true
  try {
    await deletePath(entry.path)
    showToast('已删除: ' + entry.name)
    pendingDelete.value = null
    // 图片索引同步移除，否则已删文件仍会出现在相似分组里
    removeImageRecords([entry.path]).catch(() => {})
    // 关闭已打开的对应页签：删除文件后 tab 应自动消失，而非残留并被切回
    doCloseTab(entry.path)
    bumpTree()
    if (state.page === 'files' || state.page === 'category') {
      await openDir(state.currentDir)
      await rebuildIndex(false)
    }
    if (state.selected?.path === entry.path) {
      state.selected = null
      content.value = ''
    }
  } catch (e) {
    showToast('删除失败: ' + String(e))
  } finally {
    deleting.value = false
  }
}

/** 页签绑定：content/headings/dirty 直接读写当前激活页签 */
function tabBindings() {
  const activeTab = computed<OpenTab | null>(
    () => state.tabs.find((t) => t.entry.path === state.activeTabPath) || null
  )
  const content = computed({
    get: () => activeTab.value?.content ?? '',
    set: (v: string) => {
      if (activeTab.value) {
        activeTab.value.content = v
        activeTab.value.dirty = true
      }
    }
  })
  /* ponytail: 按 content 引用缓存大纲。切页签只是换 activeTab，不该重跑全量
     marked.parse（Office md 枢纽可达 5MB，且 Office 页签根本不显示大纲）。
     上限：content 被原地改写不检测；升级：按 path + 版本号缓存。 */
  let lastSrc = ''
  let lastHeadings: MarkdownHeading[] = []
  const headings = computed<MarkdownHeading[]>(() => {
    const src = content.value
    if (src === lastSrc) return lastHeadings
    lastSrc = src
    lastHeadings = officeEditable(activeTab.value?.entry)
      ? []
      : parseMarkdown(src).headings
    return lastHeadings
  })
  const dirty = computed(() => activeTab.value?.dirty ?? false)
  return { content, headings, dirty, activeTab }
}

/**
 * 常规文本全量载入上限（字节 / 字符）：MdPreview 已做解析缓存与一次注入，5MB 内可直接编辑。
 * 超过阈值走 CodeEditor 流式只读预览（Rust 字节区间 + TextDecoder stream），不拒绝打开。
 */
const MAX_PREVIEW_CHARS = 5_000_000

// 文件关联/双击打开文档时若停留在首页/帮助/相似图，需切到工作区视图，
// 否则模板走 HomePage 分支、PreviewPane 在 v-else 中不渲染（表现为"只显示首页"）
function ensureWorkspaceView() {
  if (state.page === 'home' || state.page === 'help' || state.page === 'similar') {
    state.page = 'files'
  }
}

/** 超大文本：只建页签与指纹基线，正文由 CodeEditor 按字节区间流式装载 */
async function openStreamTab(entry: FileEntry) {
  ensureWorkspaceView()
  state.tabs.push({ entry, content: '', dirty: false, stream: true, streamRev: 0 })
  const rtab = state.tabs[state.tabs.length - 1]
  state.activeTabPath = entry.path
  state.selected = entry
  await updateFingerprint(rtab)
}

async function openTab(entry: FileEntry) {
  const existing = state.tabs.find((t) => t.entry.path === entry.path)
  if (existing) {
    ensureWorkspaceView()
    state.activeTabPath = entry.path
    state.selected = existing.entry
    return
  }

  // 压缩包：无预览/编辑能力，直接提示
  if (entry.kind === 'archive') {
    showToast('压缩包暂不支持预览')
    return
  }

  // 非文本类：图片/PDF/音视频/office → viewer 预览
  if (viewerTypeFor(entry)) {
    ensureWorkspaceView()
    state.tabs.push({ entry, content: '', dirty: false })
    // 注意：必须取 reactive 代理再赋值，raw 对象上直接写不会触发视图更新（曾导致永久 spinner）
    const rtab = state.tabs[state.tabs.length - 1]
    state.activeTabPath = entry.path
    state.selected = entry
    rtab.viewer = await buildViewer(entry)
    if (rtab.viewer.error) showToast(rtab.viewer.error)
    // docx/xlsx：Markdown 枢纽往返编辑——读为 md，保存写回原格式
    // csv/tsv 也走 office 表格引擎，但内容不经 md 枢纽，仍读原文
    if (officeEditable(entry) && !['csv', 'tsv'].includes((entry.ext || '').toLowerCase()) && !rtab.viewer.error) {
      try {
        const md = await readOfficeMd(entry.path)
        if (md.length > MAX_PREVIEW_CHARS) {
          showToast('文档过大，仅支持预览')
        } else {
          rtab.content = md
        }
      } catch {
        /* md 载入失败则仅预览 */
      }
    } else if (['csv', 'tsv'].includes((entry.ext || '').toLowerCase())) {
      // csv/tsv：编辑走文本方式，读入原文
      try {
        rtab.content = await readText(entry.path)
      } catch {
        /* 读取失败则仅预览 */
      }
    }
    await updateFingerprint(rtab)
    return
  }

  if (entry.size > MAX_PREVIEW_CHARS) {
    await openStreamTab(entry)
    return
  }
  try {
    const text = await readText(entry.path)
    if (text.length > MAX_PREVIEW_CHARS) {
      await openStreamTab(entry)
      return
    }
    state.tabs.push({ entry, content: text, dirty: false })
    ensureWorkspaceView()
    state.activeTabPath = entry.path
    state.selected = entry
    // 注意：必须取 reactive 代理再赋值，raw 对象上直接写不会触发视图更新（曾导致永久 spinner）
    const rtab = state.tabs[state.tabs.length - 1]
    // html 类：Rust 下载远端资源 + 把本地引用内联为 data: URI，返回完整 HTML；
    // 前端以 srcdoc 同源渲染（不依赖 asset://，图片显示效果同 Chrome 打开本地文件）
    if (['html', 'htm'].includes((entry.ext || '').toLowerCase())) {
      await localizeTabHtml(rtab)
    }
    await updateFingerprint(rtab)
  } catch (e) {
    showToast('读取失败: ' + String(e))
  }
}

function switchTab(path: string) {
  state.activeTabPath = path
  const t = state.tabs.find((x) => x.entry.path === path)
  if (t) state.selected = t.entry
}

function requestCloseTab(path: string) {
  requestCloseTabs([path])
}

/** 右键菜单批量关闭：只要有一个脏页签就整体确认一次，不逐个弹窗 */
function requestCloseTabs(paths: string[]) {
  if (!paths.length) return
  const hasDirty = paths.some((p) => state.tabs.find((x) => x.entry.path === p)?.dirty)
  if (hasDirty) {
    pendingClosePaths.value = paths
    return
  }
  doCloseTabs(paths)
}

function doCloseTab(path: string) {
  const i = state.tabs.findIndex((x) => x.entry.path === path)
  if (i < 0) return
  state.tabs.splice(i, 1)
  if (state.activeTabPath === path) {
    const next = state.tabs[Math.min(i, state.tabs.length - 1)]
    state.activeTabPath = next ? next.entry.path : null
    state.selected = next ? next.entry : null
  }
}

function doCloseTabs(paths: string[]) {
  for (const p of paths) doCloseTab(p)
  pendingClosePaths.value = []
}

function confirmCloseTab() {
  doCloseTabs(pendingClosePaths.value)
}

const pendingCloseMsg = computed(() => {
  const ps = pendingClosePaths.value
  if (ps.length === 1) {
    const name = state.tabs.find((x) => x.entry.path === ps[0])?.entry.name || ''
    return `「${name}」有未保存的修改，关闭后将丢失。确定关闭吗？`
  }
  return `选中的 ${ps.length} 个页签中有未保存的修改，关闭后将丢失。确定关闭吗？`
})

function closeDoc() {
  // ← 返回：关闭当前页签（脏页签先确认）
  if (state.activeTabPath) requestCloseTab(state.activeTabPath)
  else {
    state.selected = null
  }
}

/** 保存进行中锁：Ctrl/Cmd+S 连按防重入（写盘幂等，主要避免并发 toast 轰炸） */
let saving = false

async function saveCurrent() {
  if (saving) return
  const t = state.tabs.find((x) => x.entry.path === state.activeTabPath)
  if (!t) return
  // 流式页签只读且 content 为空，写盘会把大文件清空
  if (t.stream) {
    showToast('超大文件为流式只读预览，不写盘')
    return
  }
  saving = true
  try {
    const ext = (t.entry.ext || '').toLowerCase()
    if (ext === 'pdf') {
      // PDF 增量编辑：pdf-lib 在原字节上叠加改动，写回同一路径；扫描件 / 无改动不落盘
      const bytes = await paneRef.value?.savePdf?.()
      if (!bytes) { t.dirty = false; t.externalChanged = false; return }
      await writeFileBytes(t.entry.path, bytes)
    } else if (officeEditable(t.entry)) {
      // docx/xlsx/pptx 统一：Office 引擎导出编辑后的 OOXML 字节，原始字节通道写回原路径
      const bytes = await paneRef.value?.saveOffice?.()
      if (!bytes) throw new Error('Office 编辑器未就绪，导出失败')
      await writeFileBytes(t.entry.path, bytes)
    } else {
      await writeTextNoted(t)
    }
    t.dirty = false
    t.externalChanged = false
    // 必须 await：异步基线未落时下一轮轮询会误判外部变更，重读 6MB 并重建 Worker
    await updateFingerprint(t)
    // html/htm：源码已写盘，重建本地化内容并递增 rev，切回预览时 iframe 强制重载
    if (ext === 'html' || ext === 'htm') {
      await localizeTabHtml(t)
      t.htmlRev = (t.htmlRev ?? 0) + 1
    }
    // 非 office 的富预览重建；Office / PDF 编辑器按字节自行渲染，不依赖 viewer
    if (!officeEditable(t.entry) && ext !== 'pdf' && t.viewer) {
      t.viewer = await buildViewer(t.entry)
    }
    showToast('已保存')
  } catch (e) {
    showToast('保存失败: ' + String(e))
  } finally {
    saving = false
  }
}

async function writeTextNoted(t: OpenTab) {
  await writeText(t.entry.path, t.content)
}

/** 编辑 → 预览切换：自增 rev 让 HTML iframe 重新挂载；不重读磁盘，避免覆盖未保存内容 */
function refreshHtmlPreview() {
  const t = activeTab.value
  if (!t || !['html', 'htm'].includes((t.entry.ext || '').toLowerCase())) return
  t.htmlRev = (t.htmlRev ?? 0) + 1
}

/** office 原生编辑器内容变更 → 标脏 */
function markOfficeDirty() {
  const t = state.tabs.find((x) => x.entry.path === state.activeTabPath)
  if (t) t.dirty = true
}

// ── AI 助手：流式输出 + 全局浮窗 ─────────────────────────
const AI_TASKS: Record<string, { title: string; system: string }> = {
  summary: {
    title: '智能摘要',
    system: '你是一名文档助手。请用简洁的中文总结下面文档的核心要点，分条列出，不超过 200 字。'
  },
  tags: {
    title: '生成标签',
    system: '请为下面的文档生成 5 个以内、逗号分隔的中文关键词标签，仅输出标签本身。'
  },
  explain: {
    title: '内容解读',
    system: '请用通俗中文解读下面的文档内容，帮助读者快速理解其主旨与结构。'
  }
}

const aiEnabled = computed(() => state.config.ai.enabled)
const aiModelLabel = computed(() => resolveProfile(state.config.ai, 'chat')?.model || '未配置模型')
/** AI 任务可执行：AI 已启用 + 当前有打开的内容 */
const aiCanRun = computed(() => {
  if (!aiEnabled.value) return false
  return !!activeTab.value && (activeTab.value.content?.length ?? 0) > 0
})

let unlistenChunk: UnlistenFn | null = null
let unlistenDone: UnlistenFn | null = null
let unlistenError: UnlistenFn | null = null
let unlistenSummary: UnlistenFn | null = null
/** 当前批量摘要任务 id：用于屏蔽过期任务的进度事件 */
let summaryReqId = ''

function newReqId(): string {
  return `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`
}

/**
 * 批量生成 AI 摘要：命中缓存的文件直接复用（force=true 时先清缓存强制重算）。
 * 进度由后端 `ai-sum-progress` 事件驱动，完成后整体回填 store.summaries。
 */
async function runBatchSummary(paths: string[], force = false) {
  if (!aiEnabled.value) {
    showToast('请先在设置中启用 AI 并配置远程 API')
    showSettings.value = true
    return
  }
  const targets = paths.filter((p) => !!p)
  if (!targets.length) {
    showToast('当前目录没有可摘要的文件')
    return
  }
  if (state.summaryBusy) {
    showToast('摘要任务正在运行，请稍候')
    return
  }
  const reqId = newReqId()
  summaryReqId = reqId
  state.summaryBusy = true
  state.summaryDone = 0
  state.summaryTotal = targets.length
  try {
    if (force) await clearSummaries(targets)
    const res = await summarizeFiles(reqId, targets)
    if (summaryReqId !== reqId) return
    state.summaries = await loadSummaries()
    const ok = res.filter((r) => !r.error).length
    const cached = res.filter((r) => r.cached).length
    showToast(`AI 摘要完成：${ok}/${res.length}（复用缓存 ${cached}）`)
  } catch (e: any) {
    if (summaryReqId === reqId) showToast('AI 摘要失败：' + String(e?.message ?? e))
  } finally {
    if (summaryReqId === reqId) {
      state.summaryBusy = false
      state.summaryDone = state.summaryTotal
    }
  }
}

/** 列表里点「AI 摘要」：对当前可见文件（不含目录）批量生成 */
function summarizeVisible(force = false) {
  const list = showingFlat.value ? flatEntries.value : state.entries
  runBatchSummary(list.filter((e) => !e.is_dir).map((e) => e.path), force)
}

async function runAiTask(taskKey: string) {
  if (!aiEnabled.value) {
    showToast('请先在设置中启用 AI 并配置远程 API')
    showSettings.value = true
    return
  }
  if (!aiCanRun.value) {
    showToast('请先打开一个文件，再使用 AI 功能')
    return
  }
  const t = AI_TASKS[taskKey]
  if (!t) return
  const reqId = newReqId()
  aiReqId.value = reqId
  aiTitle.value = t.title
  aiResult.value = ''
  aiBusy.value = true
  aiOpen.value = true
  const prompt = activeTab.value?.content ?? ''
  const messages = [
    { role: 'system', content: t.system },
    { role: 'user', content: prompt }
  ]
  try {
    const chat = resolveProfile(state.config.ai, 'chat')
    if (!chat) throw new Error('未添加模型配置，请先在设置中添加')
    await aiChatStream(reqId, messages, chat.base_url, chat.api_key, chat.model)
  } catch (e: any) {
    // invoke 阶段的失败（请求未发出 / 非 2xx）：事件已经附带过 ai-error，这里仅兜底
    if (aiReqId.value === reqId) {
      aiResult.value += (aiResult.value ? '\n\n' : '') + '⚠️ ' + (e?.message || String(e))
    }
  } finally {
    if (aiReqId.value === reqId) aiBusy.value = false
  }
}

function openAiDrawer() {
  if (!aiEnabled.value) {
    showToast('请先在设置中启用 AI 并配置远程 API')
    showSettings.value = true
    return
  }
  aiOpen.value = true
}

onMounted(async () => {
  unlistenSummary = await listen<{ id: string; done: number; total: number; path: string }>(
    'ai-sum-progress',
    (e) => {
      if (e.payload.id !== summaryReqId) return
      state.summaryDone = e.payload.done
      state.summaryTotal = e.payload.total
    }
  )
  // 摘要缓存启动时载入：列表展示 / 搜索命中 / 树过滤都读它
  try {
    state.summaries = await loadSummaries()
  } catch {
    state.summaries = {}
  }
  unlistenChunk = await listen<{ id: string; delta: string }>('ai-chunk', (e) => {
    if (e.payload.id !== aiReqId.value) return
    aiResult.value += e.payload.delta
  })
  unlistenDone = await listen<{ id: string }>('ai-done', (e) => {
    if (e.payload.id !== aiReqId.value) return
    aiBusy.value = false
  })
  unlistenError = await listen<{ id: string; message: string }>('ai-error', (e) => {
    if (e.payload.id !== aiReqId.value) return
    aiBusy.value = false
    aiResult.value += (aiResult.value ? '\n\n' : '') + '⚠️ ' + e.payload.message
  })
})

onBeforeUnmount(() => {
  unlistenChunk?.()
  unlistenDone?.()
  unlistenError?.()
  unlistenSummary?.()
})

// ---- 右键菜单（替代 webview 默认菜单，提供文件操作） ----
interface CtxItem {
  label: string
  danger?: boolean
  action: () => void
}
const ctxMenu = ref<{ x: number; y: number; entry: FileEntry } | null>(null)

function openCtxMenu(entry: FileEntry, ev: MouseEvent) {
  ctxMenu.value = {
    x: Math.min(ev.clientX, window.innerWidth - 210),
    y: Math.min(ev.clientY, window.innerHeight - 200),
    entry
  }
}

const ctxItems = computed<CtxItem[]>(() => {
  const e = ctxMenu.value?.entry
  if (!e) return []
  const items: CtxItem[] = [
    e.is_dir
      ? { label: '打开目录', action: () => onSelect(e) }
      : { label: '打开', action: () => onSelect(e) },
    {
      label: '在 Finder 中显示',
      action: () => {
        revealItemInDir(e.path).catch((err) => showToast('打开 Finder 失败: ' + String(err)))
      }
    },
    {
      label: '复制路径',
      action: () => {
        navigator.clipboard.writeText(e.path)
        showToast('路径已复制')
      }
    }
  ]
  if (!e.is_dir) {
    items.push({
      label: '另存为…',
      action: () => {
        const m = ctxMenu.value
        if (m) openConvertMenuAt(e, m.x, m.y)
      }
    })
  }
  items.push({ label: '删除', danger: true, action: () => requestDelete(e) })
  return items
})

// ── 文件变更轮询：3s 比对指纹，外部改动自动刷新（全应用仅此一处实现） ──────────────────

/** 轮询间隔（ms）：应用外改动文件的感知延迟上限 */
const WATCH_POLL_MS = 3000
let watchTimer: ReturnType<typeof setInterval> | null = null

/**
 * 轮询自动刷新：取当前页签文件指纹，与打开 / 上次刷新时比对。
 * - 不同且页签 dirty（有未存修改）：只打变更标点，不覆盖用户内容
 * - 不同且干净：走刷新主体（轻 toast，无确认弹窗）
 * - 本地化 / 刷新进行中：跳过本轮；指纹命令不可用（旧后端）静默跳过
 */
async function pollFileChanges() {
  const t = activeTab.value
  if (!t || t.entry.kind === 'archive') return
  if (refreshing || saving || t.localizing || t.htmlLocalizing) return
  let fp: string | null = null
  try {
    fp = await fileFingerprint(t.entry.path)
  } catch {
    return
  }
  if (!fp || fp === t.fingerprint) return
  if (t.fingerprint == null) {
    // 打开时没取到指纹（命令暂不可用）：补齐基线，避免误判为变更立刻刷新
    t.fingerprint = fp
    return
  }
  if (t.dirty) {
    t.externalChanged = true
    return
  }
  await doRefreshDoc(t, true)
}

onMounted(() => {
  // 抑制 webview 默认右键菜单（输入框/可编辑区保留系统菜单）
  document.addEventListener('contextmenu', (ev) => {
    const t = ev.target as HTMLElement | null
    if (!t?.closest('input, textarea, [contenteditable="true"]')) ev.preventDefault()
  })
  // 调试模式快捷键：Cmd/Ctrl+Shift+I 或 F12 打开/关闭 Webview 调试器
  window.addEventListener('keydown', onDevtoolsKey)
  // 保存快捷键：Ctrl+S（Win/Linux）/ Cmd+S（mac），不区分平台联合判断
  window.addEventListener('keydown', onSaveKey)
  // 文档自动刷新：3s 轮询当前页签文件指纹（dirty 时只标记，不覆盖未存内容）
  watchTimer = setInterval(() => void pollFileChanges(), WATCH_POLL_MS)
  // 空闲时预加载 office 预览库 chunk，消除首次打开 office 文件的卡顿
  const idle = (window as any).requestIdleCallback || ((cb: any) => setTimeout(cb, 1500))
  idle(() => {
    import('vue-files-preview/lib/style.css').catch(() => {})
    import('vue-files-preview').catch(() => {})
  })
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onDevtoolsKey)
  window.removeEventListener('keydown', onSaveKey)
  if (watchTimer) clearInterval(watchTimer)
  watchTimer = null
})

function onDevtoolsKey(e: KeyboardEvent) {
  if (e.key === 'F12' || ((e.metaKey || e.ctrlKey) && e.shiftKey && e.code === 'KeyI')) {
    e.preventDefault()
    invoke('toggle_devtools').catch(() => {})
  }
}

/**
 * 保存快捷键：Ctrl+S / Cmd+S → preventDefault（拦住浏览器「保存网页」）后走 saveCurrent。
 * 连按防重入在 saveCurrent 内（saving 锁）。已知限制：iframe 聚焦时按键被 iframe 吃掉，收不到。
 */
function onSaveKey(e: KeyboardEvent) {
  if ((e.metaKey || e.ctrlKey) && (e.key === 's' || e.key === 'S' || e.code === 'KeyS')) {
    e.preventDefault()
    void saveCurrent()
  }
}

onMounted(init)
</script>

<template>
  <div class="layout">
    <Sidebar
      v-show="!sidebarCollapsed"
      :style="{ width: sidebarWidth + 'px' }"
      :theme="theme"
      @navigate="navigate"
      @search="doSearch"
      @open-settings="showSettings = true"
      @ai-action="runAiTask"
      @open-root="openRoot"
      @add-root="addRoot"
      @collapse="sidebarCollapsed = true"
      @open-entry="onSelect"
      @toggle-theme="toggleTheme"
      @manage-roots="showLibDialog = true"
      @remove-root="requestRemoveRoot"
      @new-file="openNewFile"
      @import-article="openImportArticle"
      @refresh="refreshAll"
      @entry-context="openCtxMenu"
    />
    <div
      v-show="!sidebarCollapsed"
      class="v-resizer"
      title="拖动调整宽度，点击收起"
      @mousedown.prevent="startResize($event)"
    ></div>
    <button
      v-if="sidebarCollapsed"
      class="edge-fab left"
      title="展开侧栏"
      @click="sidebarCollapsed = false"
    >›</button>
    <div class="main-col">
      <!-- <div class="topbar">
        <div class="topbar-left">
          <div class="topbar-title">{{ pageTitle }}</div>
        </div>
      </div> -->

      <HomePage
        v-if="state.page === 'home'"
        @navigate="navigate"
        @rescan="rebuildIndex()"
        @open-settings="showSettings = true"
        @open-root="openRoot"
        @add-root="addRoot"
        @import-article="openImportArticle"
      />
      <HelpPage v-else-if="state.page === 'help'" @open-settings="showSettings = true" />

      <SimilarImages
        v-else-if="state.page === 'similar'"
        @open-file="onSimilarOpen"
        @delete="onSimilarDelete"
        @toast="showToast"
      />

      <template v-else>
        <!-- 文档打开：直接全宽预览（树在左侧资料库中） -->
        <PreviewPane
          v-if="state.selected"
          ref="paneRef"
          class="wb-full"
          :entry="state.selected"
            :content="content"
            :headings="headings"
            :dirty="dirty"
            :kind-label="KIND_LABEL"
            :tabs="state.tabs"
            :active-tab-path="state.activeTabPath"
            :viewer="activeViewer"
            :base-path="activeBaseDir"
            :doc-path="activeTab ? activeTab.entry.path : null"
            :edit-on-open="justCreatedPath"
            :theme="theme"
            @switch-tab="switchTab"
            @close-tab="requestCloseTab"
            @close-tabs="requestCloseTabs"
            @refresh-html="refreshHtmlPreview"
            @save="saveCurrent"
            @save-as="saveAsFromPane"
            @image-saved="onImageSaved"
            @update:content="content = $event"
            @close="closeDoc"
            @open-ai="openAiDrawer"
            @dirty="markOfficeDirty"
            @refresh-doc="onRefreshDoc"
            @localizing="onMdLocalizing"
            @toast="showToast"
          />
        <FileBrowser
          v-else
          class="wb-full"
          :current-dir="state.currentDir"
          :entries="showingFlat ? flatEntries : state.entries"
          :searching="state.searching"
          :search-active="!!state.searchResults.length"
          :mode="showingFlat ? 'flat' : 'browse'"
          :flat-title="pageTitle"
          :active-path="state.activeTabPath"
          @open="onSelect"
          @delete="requestDelete"
          @rename="onRename"
          @up="openDir(currentParent)"
          @open-dir="openDir"
          @new-file="openNewFile"
          @import-article="openImportArticle"
          @search="doSearch"
          @entry-context="openCtxMenu"
          @summarize="(force) => summarizeVisible(force)"
          @summarize-one="(e, force) => runBatchSummary([e.path], force)"
          v-model:query="state.searchQuery"
        />
      </template>
    </div>

    <SettingsDialog
      v-if="showSettings"
      :config="state.config"
      @close="showSettings = false"
      @saved="(c) => (state.config = c)"
    />

    <LibraryDialog
      v-if="showLibDialog"
      :config="state.config"
      @close="showLibDialog = false"
      @saved="onLibSaved"
      @open-root="onLibOpenRoot"
    />

    <NewFileDialog
      v-if="showNewFile"
      :default-dir="newFileDir"
      @close="showNewFile = false"
      @create="createNewFile"
    />

    <ImportArticleDialog
      v-if="showImport"
      :default-dir="importDir"
      @close="showImport = false"
      @imported="handleImport"
    />

    <ConfirmDialog
      v-if="pendingDelete"
      title="确认删除"
      :message="`确定要删除「${pendingDelete.name}」吗？此操作不可恢复。`"
      :danger="true"
      :busy="deleting"
      confirm-text="删除"
      @confirm="confirmDelete"
      @cancel="pendingDelete = null"
    />

    <ConfirmDialog
      v-if="pendingRemoveRoot"
      title="移除资料库"
      :message="`确定将「${pendingRemoveRoot.split('/').filter(Boolean).pop()}」从资料库移除吗？仅注销该目录（不删除文件夹），文件仍保留在磁盘，可随时重新添加。`"
      :danger="false"
      confirm-text="移除"
      @confirm="confirmRemoveRoot"
      @cancel="pendingRemoveRoot = null"
    />

    <ConfirmDialog
      v-if="pendingClosePaths.length"
      title="关闭页签"
      :message="pendingCloseMsg"
      :danger="true"
      confirm-text="丢弃并关闭"
      @confirm="confirmCloseTab"
      @cancel="pendingClosePaths = []"
    />

    <ConfirmDialog
      v-if="pendingRefresh"
      title="刷新文档"
      :message="`「${activeTab ? activeTab.entry.name : ''}」有未保存的修改，刷新将丢弃。确定刷新吗？`"
      :danger="true"
      confirm-text="丢弃并刷新"
      @confirm="confirmRefreshDiscard"
      @cancel="pendingRefresh = false"
    />

    <!-- 自定义右键菜单 -->
    <div
      v-if="ctxMenu"
      class="ctx-overlay"
      @click="ctxMenu = null"
      @contextmenu.prevent="ctxMenu = null"
    >
      <div
        class="ctx-menu"
        :style="{ left: ctxMenu.x + 'px', top: ctxMenu.y + 'px' }"
      >
        <button
          v-for="it in ctxItems"
          :key="it.label"
          class="ctx-item"
          :class="{ danger: it.danger }"
          @click.stop="it.action(); ctxMenu = null"
        >{{ it.label }}</button>
      </div>
    </div>

    <div v-if="toast" class="toast">{{ toast }}</div>

    <!-- 另存为：目标格式浮层（预览页头按钮 / 右键菜单共用同一实例） -->
    <ConvertMenu
      v-if="convertMenu"
      :key="convertMenu.entry.path"
      :entry="convertMenu.entry"
      :x="convertMenu.x"
      :y="convertMenu.y"
      @pick="pickConvertTarget"
      @close="convertMenu = null"
    />

    <!-- AI 助手：右下角 FAB + 流式浮窗（全局可用，不依赖具体页签） -->
    <AiDrawer
      :open="aiOpen"
      :enabled="aiEnabled"
      :title="aiTitle"
      :result="aiResult"
      :busy="aiBusy"
      :can-run="aiCanRun"
      :model-label="aiModelLabel"
      @update:open="aiOpen = $event"
      @task="runAiTask"
    />
  </div>
</template>

<style src="./App.css"></style>
