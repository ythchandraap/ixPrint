<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";
import { confirm } from "@tauri-apps/plugin-dialog";
import { Copy, Globe, KeyRound, Plus, Trash2 } from "lucide-vue-next";
import EmptyState from "@/shared/ui/EmptyState.vue";
import { api, errorText, type Config, type TokenUse } from "@/shared/api";

const props = defineProps<{ config: Config; localIp: string }>();
const emit = defineEmits<{
  (e: "config", config: Config): void;
  (e: "notify", message: string, error?: boolean): void;
  (e: "copy", text: string): void;
}>();

const newName = ref("");
const creating = ref(false);
const listingBusy = ref(false);
/** Token just created: shown once, until dismissed. */
const fresh = ref<{ name: string; token: string } | null>(null);
const usage = ref<Record<string, TokenUse>>({});
let timer: number | undefined;
const apps = ref<string[]>([]);
const appsError = ref(false);
const revoking = ref("");
let refreshId = 0;

async function loadApps() {
  const id = ++refreshId;
  try {
    const origins = await api.connectedApps();
    if (id !== refreshId) return;
    apps.value = origins;
    appsError.value = false;
  } catch {
    if (id === refreshId) appsError.value = true;
  }
}

async function disconnect(origin: string) {
  if (revoking.value) return;
  revoking.value = origin;
  try {
    if (!(await confirm(`Revoke access for ${origin}? This site will need your approval to reconnect.`, {
      title: "ix.print",
      kind: "warning",
    }))) return;
    await api.revokeApp(origin);
    refreshId++;
    apps.value = apps.value.filter((app) => app !== origin);
    emit("notify", "Access revoked");
  } catch (e) {
    emit("notify", errorText(e), true);
  } finally {
    revoking.value = "";
  }
}

async function loadUsage() {
  void loadApps();
  try {
    usage.value = await api.tokenUsage();
  } catch {
    // keep the last values
  }
}
onMounted(() => {
  loadUsage();
  timer = window.setInterval(loadUsage, 5000);
});
onBeforeUnmount(() => clearInterval(timer));

async function create() {
  creating.value = true;
  try {
    const { token, config } = await api.createToken(newName.value);
    fresh.value = { name: newName.value.trim(), token };
    newName.value = "";
    emit("config", config);
  } catch (e) {
    emit("notify", errorText(e), true);
  } finally {
    creating.value = false;
  }
}

async function revoke(id: string, name: string) {
  const ok = await confirm(`Revoke token "${name}"? Applications using it will no longer be able to print.`, {
    title: "ix.print",
    kind: "warning",
  });
  if (!ok) return;
  try {
    emit("config", await api.revokeToken(id));
    emit("notify", `Token "${name}" revoked`);
  } catch (e) {
    emit("notify", errorText(e), true);
  }
}

async function toggleRequired(event: Event) {
  const input = event.target as HTMLInputElement;
  try {
    emit("config", await api.setRequireToken(input.checked));
    emit("notify", input.checked ? "Token is now required" : "Token is no longer required");
  } catch (e) {
    input.checked = props.config.require_token;
    emit("notify", errorText(e), true);
  }
}

async function setListingEnabled(event: Event) {
  const enabled = (event.target as HTMLInputElement).checked;
  listingBusy.value = true;
  try {
    emit("config", await api.setPresetListEndpointEnabled(enabled));
  } catch (e) {
    emit("notify", errorText(e), true);
  } finally {
    listingBusy.value = false;
  }
}

const newOrigin = ref("");
const anyOrigin = () => props.config.allowed_origins.includes("*");

async function saveOrigins(origins: string[], message: string) {
  try {
    emit("config", await api.setAllowedOrigins(origins));
    emit("notify", message);
    return true;
  } catch (e) {
    emit("notify", errorText(e), true);
    return false;
  }
}

async function addOrigin() {
  const origin = newOrigin.value.trim();
  if (await saveOrigins([...props.config.allowed_origins, origin], `${origin} allowed`)) newOrigin.value = "";
}

async function removeOrigin(origin: string) {
  const label = origin === "*" ? "all websites" : origin;
  const ok = await confirm(
    `Remove permission for ${label}? Web apps there will no longer be able to call the API from a browser.`,
    {
      title: "ix.print",
      kind: "warning",
    },
  );
  if (ok)
    await saveOrigins(
      props.config.allowed_origins.filter((o) => o !== origin),
      `Permission for ${label} removed`,
    );
}

const when = (iso: string) => new Date(iso).toLocaleString("en-GB", { dateStyle: "medium", timeStyle: "short" });
</script>

<template>
  <section class="stack">
    <fieldset class="stack tight">
      <legend>Connected apps</legend>
      <p v-if="appsError" role="alert" class="warn-text">Could not refresh connections. Retrying in 5 seconds.</p>
      <p v-else-if="!apps.length" class="hint">Approve a connection in ix.print when a local browser app requests access.</p>
      <div v-for="origin in apps" :key="origin" class="row">
        <code class="grow min0 app-origin">{{ origin }}</code>
        <button class="danger" :disabled="!!revoking" :aria-label="`Revoke access for ${origin}`" @click="disconnect(origin)">
          Revoke
        </button>
      </div>
    </fieldset>

    <div :class="['card', 'stack', 'tight', config.require_token ? 'secure' : 'open']">
      <label class="row check">
        <input type="checkbox" :checked="config.require_token" @change="toggleRequired" />
        <strong class="grow">Require a token to access the API</strong>
      </label>
      <p v-if="config.require_token && !config.tokens.length" class="warn-text small-text">
        Create a token for clients that use the original API. Paired apps use separate credentials.
      </p>
      <p v-else-if="config.require_token" class="hint">
        Only apps with a valid token can use port {{ config.server_port }}.
      </p>
      <p v-else class="warn-text small-text">
        ⚠ Anyone {{ config.lan_access ? "on the network" : "on this computer" }} at {{ localIp }}:{{
          config.server_port
        }}
        can print until this is enabled.
      </p>
    </div>

    <fieldset class="stack tight">
      <legend>Shared preset listing</legend>
      <label class="row check">
        <input
          type="checkbox"
          :checked="config.preset_list_endpoint_enabled"
          :disabled="listingBusy"
          @change="setListingEnabled"
        />
        <span class="grow">Allow API listing</span>
        <span class="meta">{{ config.preset_list_endpoint_enabled ? "Enabled" : "Disabled" }}</span>
      </label>
      <p class="hint">
        Token-authenticated computers can fetch shared published presets, including designs and sample data. With listing
        off, they need the preset name.
      </p>
    </fieldset>

    <div v-if="fresh" class="card stack tight fresh">
      <strong>Token "{{ fresh.name }}" created</strong>
      <p class="small-text">Copy it now. This token is <b>shown only once</b>; ix.print stores only its hash.</p>
      <div class="row">
        <code class="grow token">{{ fresh.token }}</code>
        <button class="icon" title="Copy token" aria-label="Copy token" @click="emit('copy', fresh.token)"><Copy :size="16" /></button>
      </div>
      <div class="row end">
        <button class="ghost small" @click="fresh = null">Already copied</button>
      </div>
    </div>

    <form class="row" @submit.prevent="create">
      <input v-model="newName" class="grow" maxlength="64" required placeholder="Application name, e.g. ERP or till" />
      <button class="primary small" type="submit" :disabled="creating"><KeyRound :size="14" /> Create token</button>
    </form>

    <EmptyState
      v-if="!config.tokens.length"
      :icon="KeyRound"
      title="No tokens yet"
      text="Create a token for each application that prints, then enable “Require a token”."
    />
    <div v-for="t in config.tokens" :key="t.id" class="card row">
      <div class="grow min0">
        <div class="row tight">
          <strong class="truncate">{{ t.name }}</strong>
          <code class="meta">{{ t.hint }}</code>
        </div>
        <div class="meta">Created {{ when(t.created_at) }}</div>
        <div class="meta">
          <template v-if="usage[t.id]"
            >Last used {{ when(usage[t.id].time) }} by {{ usage[t.id].client ?? "?" }}</template
          >
          <template v-else>Not used since ix.print started</template>
        </div>
      </div>
      <button class="icon danger" title="Revoke token" :aria-label="`Revoke token ${t.name}`" @click="revoke(t.id, t.name)"><Trash2 :size="16" /></button>
    </div>

    <fieldset class="stack tight">
      <legend>Allowed websites</legend>
      <p class="small-text">Only affects browser calls — server apps and curl aren't affected.</p>
      <p v-if="anyOrigin()" class="warn-text small-text">
        ⚠ <code>*</code> allows every website. Replace it with your web app's address, then remove <code>*</code>.
      </p>
      <p v-else-if="!config.allowed_origins.length" class="hint">No websites are allowed on the original API.</p>
      <div v-for="o in config.allowed_origins" :key="o" class="card row">
        <Globe :size="16" />
        <code class="grow truncate">{{ o === "*" ? "* (all websites)" : o }}</code>
        <button class="icon danger" title="Remove permission" :aria-label="`Remove website permission for ${o}`" @click="removeOrigin(o)"><Trash2 :size="16" /></button>
      </div>
      <form class="row" @submit.prevent="addOrigin">
        <input v-model="newOrigin" class="grow" required placeholder="https://app.example.com" />
        <button class="primary small" type="submit"><Plus :size="14" /> Allow</button>
      </form>
      <p class="hint">Scheme, host and port only — no path.</p>
    </fieldset>

    <fieldset>
      <legend>How to use</legend>
      <p class="small-text">Send the token with every request (choose one):</p>
      <pre class="settings">
Authorization: Bearer fxp_…
X-Api-Token: fxp_…
?token=fxp_…</pre>
      <p class="hint">Avoid <code>?token=</code>: it's recorded in logs and browser history.</p>
    </fieldset>
  </section>
</template>

<style scoped>
.secure {
  border-color: var(--ok);
}
.open {
  border-color: var(--warn);
}
.fresh {
  border-color: var(--brand);
  background: var(--brand-pale);
  color: var(--text);
}
.app-origin {
  overflow-wrap: anywhere;
  font-family: var(--font-mono);
}
.token {
  font-family: var(--font-mono);
  font-size: 12px;
  word-break: break-all;
  background: var(--surface);
  padding: 6px 8px;
  border-radius: 6px;
  user-select: all;
}
</style>
