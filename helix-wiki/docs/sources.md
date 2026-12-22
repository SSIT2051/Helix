# United source catalogue

Hydra and Yamata feeds in one list. The catalogue is rebuilt every two days and deduplicated by feed URL.

<div class="source-toolbar">
  <input v-model="query" type="search" placeholder="Search sources" aria-label="Search sources" />
  <select v-model="origin">
    <option value="all">All origins</option>
    <option value="hydra">Hydra</option>
    <option value="yamata">Yamata</option>
  </select>
  <span class="source-meta">{{ filtered.length }} of {{ sources.length }}</span>
</div>

<div v-if="loading" class="source-meta">Loading catalogue...</div>
<p v-else-if="error" class="source-meta">{{ error }}</p>
<div v-else class="source-grid">
  <article v-for="source in filtered" :key="source.id" class="source-card">
    <span class="source-badge">{{ source.origins.join(" + ") }}</span>
    <strong>{{ source.title }}</strong>
    <p v-if="source.description">{{ source.description }}</p>
    <a :href="source.url || source.mirrorUrl" target="_blank" rel="noreferrer">
      {{ source.url ? "open source feed" : "open mirror feed" }}
    </a>
  </article>
</div>

<p v-if="!loading && !error && filtered.length === 0" class="source-meta">No source matches that search.</p>

<script setup>
import { computed, onMounted, ref } from "vue";

const sources = ref([]);
const loading = ref(true);
const error = ref("");
const query = ref("");
const origin = ref("all");

const filtered = computed(() => {
  const needle = query.value.trim().toLowerCase();
  return sources.value.filter((source) => {
    const matchesOrigin =
      origin.value === "all" || source.origins.includes(origin.value);
    const matchesQuery =
      !needle ||
      source.title.toLowerCase().includes(needle) ||
      (source.description || "").toLowerCase().includes(needle);
    return matchesOrigin && matchesQuery;
  });
});

onMounted(async () => {
  try {
    const response = await fetch("/sources.json");
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    const data = await response.json();
    sources.value = data.sources || [];
  } catch (reason) {
    error.value = `Could not load the catalogue: ${reason.message}`;
  } finally {
    loading.value = false;
  }
});
</script>

<style scoped>
.source-toolbar {
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
  align-items: center;
  margin: 20px 0;
}

.source-toolbar input,
.source-toolbar select {
  border: 1px solid var(--vp-c-divider);
  border-radius: 9px;
  padding: 8px 11px;
  background: var(--vp-c-bg-soft);
  color: var(--vp-c-text-1);
  font: inherit;
}

.source-toolbar input {
  min-width: 220px;
  flex: 1;
}
</style>
