<script setup lang="ts">
import { computed } from "vue";
import type { Template } from "@/shared/api";
import AutocompleteField from "@/shared/ui/AutocompleteField.vue";

type ListLayout = Extract<NonNullable<Template["layout"]>, { mode: "list" }>;
const props = defineProps<{
  t: Template;
  list: ListLayout | null;
  quickSizes: [string, number, number][];
  footerOptions: { value: string; label: string }[];
}>();
const emit = defineEmits<{ "set-mode": [mode: "label" | "list"] }>();

const capacity = computed(() => {
  if (!props.list || props.list.roll) return "";
  const { header_mm, row_mm, footer_mm, footer } = props.list;
  const height = props.t.height_mm;
  if (![height, header_mm, row_mm, footer_mm].every(Number.isFinite) ||
      row_mm < 1 || header_mm < 0 || footer_mm < 0) return "Check page and band sizes.";

  const available = height - header_mm - footer_mm;
  const rows = Math.floor((available + 0.01) / row_mm);
  if (rows < 1) return "Header, row and footer don’t fit on one page.";
  const full = Math.floor((height - header_mm + 0.01) / row_mm);
  if (footer === "last_page" && full > rows) {
    return `${full} items per page. The footer fits with up to ${rows} ${rows === 1 ? "item" : "items"}. Otherwise it prints on a separate page.`;
  }
  const unit = rows === 1 ? "item" : "items";
  if (footer === "last_page" && footer_mm > 0) return `${rows} ${unit} per page, including the last page.`;
  const remaining = Math.max(0, Math.round((available - rows * row_mm) * 100) / 100);
  return `${rows} ${unit} per page · ${remaining} mm remaining`;
});
</script>

<template>
  <div class="page-panel stack" data-inspector-tab="page">
    <div class="page-mode segmented" role="group" aria-label="Page mode">
      <button type="button" :class="{ on: !list }" :aria-pressed="!list" @click="emit('set-mode', 'label')">Label</button>
      <button type="button" :class="{ on: !!list }" :aria-pressed="!!list" @click="emit('set-mode', 'list')">List</button>
    </div>
    <p v-if="!list" class="hint">One item per page.</p>
    <div class="page-dimensions">
      <label class="field"><span>Page width (mm)</span><input v-model.number="t.width_mm" type="number" min="5" max="2000" step="any" required /></label>
      <label v-if="!list?.roll" class="field"><span>Page height (mm)</span><input v-model.number="t.height_mm" type="number" min="5" max="2000" step="any" required /></label>
    </div>

    <template v-if="list">
      <section class="page-section stack tight">
        <h3>Bands</h3>
        <p class="hint">Header and footer frame the repeated rows.</p>
        <details>
          <summary class="link-summary">Band behavior</summary>
          <p class="hint">The header is printed at the top of each page, the row repeats for each item, and the footer {{ list.footer === "every_page" ? "appears at the bottom of each page" : "appears once after the last row" }}. Elements are assigned to a band according to their canvas position.</p>
        </details>
        <div class="page-bands">
          <label class="field"><span>Header (mm)</span><input v-model.number="list.header_mm" type="number" min="0" step="any" /></label>
          <label class="field"><span>Row (mm)</span><input v-model.number="list.row_mm" type="number" min="1" step="any" /></label>
          <label class="field"><span>Footer (mm)</span><input v-model.number="list.footer_mm" type="number" min="0" step="any" /></label>
        </div>
        <label class="field"><span>Footer placement</span><AutocompleteField v-model="list.footer" :options="footerOptions" aria-label="Footer placement" /></label>
        <label class="row check"><input v-model="list.roll" type="checkbox" /> Roll/receipt: height follows content</label>
        <p v-if="!list.roll" class="hint" role="status">{{ capacity }}</p>
      </section>
    </template>

    <section v-if="!list?.roll" class="page-section stack tight">
      <h3>Quick sizes</h3>
      <details class="quick-size-menu">
        <summary class="ghost small">Choose size</summary>
        <div class="quick-size-options">
          <button v-for="[label, width, height] in quickSizes" :key="label" type="button" @click="[t.width_mm, t.height_mm] = [width, height]">{{ label }} mm</button>
        </div>
      </details>
    </section>
  </div>
</template>
