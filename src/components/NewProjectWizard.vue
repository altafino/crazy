<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import type { FieldError, NewProjectRequest_Deserialize, ProjectKind, ProjectSummary } from "../bindings";
import { KIND_LABELS } from "../lib/call";
import { useDoctorStore } from "../stores/doctor";
import { pickPath } from "../lib/pick";
import { useGithubStore } from "../stores/github";
import { useNavStore } from "../stores/nav";
import { useProjectsStore } from "../stores/projects";
import { useToastStore } from "../stores/toast";
import { commands } from "../bindings";
import { ghErrorText } from "./github/errors";
import { useSettingsStore } from "../stores/settings";
import Modal from "./Modal.vue";
import { planPrompt } from "../lib/plan";
import { pickPicture } from "../lib/projectIcons";

const emit = defineEmits<{ close: []; created: [ProjectSummary] }>();
const projects = useProjectsStore();
const settings = useSettingsStore();
const gh = useGithubStore();
const nav = useNavStore();
const toast = useToastStore();
const doctor = useDoctorStore();

const KINDS = Object.keys(KIND_LABELS) as ProjectKind[];
const kind = ref<ProjectKind>("app");
const isGame = computed(() => kind.value !== "app");
const isGodot = computed(() => kind.value === "godotGame");
// Godot runs on the user's own install: say so before they create a project they can't preview.
const godotMissing = computed(() => {
  const tool = doctor.report?.tools.find((t) => t.id === "godot");
  return !!tool && tool.state !== "installed";
});
watch(kind, (k) => {
  if (k === "godotGame") {
    database.value = false;
    if (!doctor.report && !doctor.loading) void doctor.run(false);
  }
});

const name = ref("");
const description = ref("");
const slug = ref("");
const slugEdited = ref(false);
const parentDir = ref(settings.settings?.defaultProjectsDir ?? "");
const identifier = ref("");
const initGit = ref(true);
const createGh = ref(false);
const database = ref(false);
// Optional app icon: the picked file, its preview (as it will look) and why it was refused.
const iconPath = ref<string | null>(null);
const iconPreview = ref<string | null>(null);
const iconError = ref("");
async function chooseIcon() {
  const path = await pickPicture();
  if (!path) return;
  const r = await commands.previewIcon(path);
  if (r.status === "error") {
    iconError.value = r.error.message;
    return;
  }
  iconError.value = "";
  iconPath.value = path;
  iconPreview.value = r.data;
}
function clearIcon() {
  iconPath.value = null;
  iconPreview.value = null;
  iconError.value = "";
}
const ghOn = computed(() => initGit.value && createGh.value);
const gh_hint = computed(() => {
  if (!initGit.value) return "Needs Git";
  if (signedIn.value) return `as ${gh.login()}`;
  return createGh.value ? "You'll sign in on the project's GitHub tab" : "";
});
const signedIn = computed(() => gh.auth?.kind === "signedIn");
watch(initGit, (g) => {
  if (!g) createGh.value = false;
});
onMounted(() => {
  if (!gh.auth) void gh.check();
});

const errors = ref<FieldError[]>([]);
const message = ref("");
const validating = ref(false);
const busy = ref(false);

/** Lowercase ASCII slug; the backend stays the authority and re-validates. */
function slugify(s: string): string {
  return s.normalize("NFKD").replace(/[̀-ͯ]/g, "").toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "");
}

const FIELDS = ["name", "slug", "identifier", "parentDir"];
const errFor = (f: string) => errors.value.filter((e) => e.field === f);
const otherErrors = computed(() => errors.value.filter((e) => !FIELDS.includes(e.field)));
const describedBy = (f: string, hint?: string) => [hint, errFor(f).length ? `${f}-err` : ""].filter(Boolean).join(" ") || undefined;

const target = computed(() => `${parentDir.value.replace(/\/+$/, "")}/${slug.value}`);
const canCreate = computed(
  () => !busy.value && !validating.value && errors.value.length === 0 && !!name.value.trim() && !!slug.value && !!parentDir.value.trim(),
);

function request(): NewProjectRequest_Deserialize {
  return {
    name: name.value,
    slug: slugEdited.value ? slug.value : null,
    parentDir: parentDir.value,
    identifier: identifier.value.trim() || null,
    initGit: initGit.value,
    kind: kind.value,
    database: database.value && !isGodot.value,
    icon: iconPath.value,
    createGithub: ghOn.value ? { name: slug.value, private: true, description: null } : null,
  };
}

watch(name, (n) => {
  if (!slugEdited.value) slug.value = slugify(n);
});
watch(
  () => settings.settings?.defaultProjectsDir,
  (d) => {
    if (d && !parentDir.value) parentDir.value = d;
  },
);

let timer: ReturnType<typeof setTimeout> | undefined;
let seq = 0;

watch([name, slug, parentDir, identifier, kind, database], () => {
  clearTimeout(timer);
  seq++;
  message.value = "";
  if (!name.value.trim()) {
    errors.value = [];
    validating.value = false;
    return;
  }
  validating.value = true;
  timer = setTimeout(validate, 300);
});
onBeforeUnmount(() => clearTimeout(timer));

async function validate() {
  const mine = ++seq;
  const r = await projects.validate(request());
  if (mine !== seq) return; // input changed while in flight
  validating.value = false;
  errors.value = r.ok ? r.data : r.error.fieldErrors;
  message.value = r.ok ? "" : r.error.message;
}

async function browse() {
  const p = await pickPath(true, parentDir.value);
  if (p) parentDir.value = p;
}

/** Never rolls back the local project (M5-DR13). True when the project should open on its GitHub tab. */
async function createRepo(p: ProjectSummary): Promise<boolean> {
  if (!signedIn.value) return true;
  try {
    const r = await commands.githubCreateRepo(p.id, slug.value || p.slug, true, null);
    if (r.status === "ok") {
      toast.show("Created a private GitHub repository");
      return false;
    }
    toast.show(ghErrorText(r.error, slug.value || p.slug));
  } catch {
    toast.show(ghErrorText({ kind: "gh", message: "" }));
  }
  return true;
}

async function submit() {
  if (!canCreate.value) return; // also stops a double click / Enter while in flight
  busy.value = true;
  const r = await projects.create(request());
  // Stay busy through the GitHub create so a second click can't start another project.
  const goGithub = r.ok && ghOn.value ? await createRepo(r.data) : false;
  busy.value = false;
  if (r.ok) {
    emit("created", r.data);
    emit("close");
    const text = description.value.trim();
    if (text) {
      // Chat gets the plan prompt in Plan first; nothing runs. The GitHub tab still wins the view.
      nav.openProject(r.data.id);
      nav.askClaude({ projectId: r.data.id, text: planPrompt(text), mode: "plan" });
    }
    if (goGithub) {
      nav.openProject(r.data.id);
      nav.tab = "github";
    }
  } else {
    errors.value = r.error.fieldErrors;
    message.value = r.error.message;
  }
}
</script>

<template>
  <Modal title="New project" @close="emit('close')">
    <form novalidate @submit.prevent="submit">
      <div class="field">
        <label for="np-name">Name</label>
        <input id="np-name" v-model="name" class="input" autocomplete="off" required :aria-invalid="errFor('name').length > 0" :aria-describedby="describedBy('name')" />
        <p v-for="e in errFor('name')" id="name-err" :key="e.message" class="field-error">{{ e.message }}</p>
      </div>

      <fieldset class="field kinds">
        <legend class="label">Kind</legend>
        <label v-for="k in KINDS" :key="k" class="kind" :class="{ on: kind === k }">
          <input v-model="kind" type="radio" name="np-kind" :value="k" :aria-describedby="`np-kind-${k}`" />
          <span class="kind-text">
            <span class="kind-name">{{ KIND_LABELS[k].name }}</span>
            <span :id="`np-kind-${k}`" class="muted kind-hint">{{ KIND_LABELS[k].hint }}</span>
            <span class="muted mono kind-stack">{{ KIND_LABELS[k].stack }}</span>
          </span>
        </label>
        <p v-if="isGodot && godotMissing" class="warn" role="status">Godot isn't installed. You can create the game now; Preview and Build need Godot 4.3 or newer (see Environment Doctor).</p>
      </fieldset>

      <div class="field">
        <label for="np-desc">{{ isGame ? "What should this game be? (optional)" : "What should this app do? (optional)" }}</label>
        <textarea id="np-desc" v-model="description" class="input" rows="3" aria-describedby="np-desc-hint"></textarea>
        <p id="np-desc-hint" class="muted desc-hint">Claude turns this into a plan you can work through. Nothing runs until you press Run.</p>
      </div>

      <div class="field">
        <label for="np-slug">Slug</label>
        <input
          id="np-slug" v-model="slug" class="input mono" autocomplete="off"
          :aria-invalid="errFor('slug').length > 0" :aria-describedby="describedBy('slug')"
          @input="slugEdited = slug !== ''"
        />
        <p v-for="e in errFor('slug')" id="slug-err" :key="e.message" class="field-error">{{ e.message }}</p>
      </div>

      <div class="field">
        <label for="np-parent">Parent folder</label>
        <div class="row">
          <input id="np-parent" v-model="parentDir" class="input mono" autocomplete="off" :aria-invalid="errFor('parentDir').length > 0" :aria-describedby="describedBy('parentDir', 'np-target')" />
          <button type="button" class="btn" @click="browse">Browse…</button>
        </div>
        <p v-for="e in errFor('parentDir')" id="parentDir-err" :key="e.message" class="field-error">{{ e.message }}</p>
      </div>
      <p id="np-target" class="muted mono target">Will create: {{ target }}</p>

      <div class="field">
        <label for="np-ident">Bundle identifier (optional)</label>
        <input id="np-ident" v-model="identifier" class="input mono" autocomplete="off" placeholder="derived from slug" :aria-invalid="errFor('identifier').length > 0" :aria-describedby="describedBy('identifier')" />
        <p v-for="e in errFor('identifier')" id="identifier-err" :key="e.message" class="field-error">{{ e.message }}</p>
      </div>

      <div class="field">
        <span class="label">App icon (optional)</span>
        <div class="row icon-row">
          <img v-if="iconPreview" class="icon-preview" :src="iconPreview" alt="Chosen app icon" width="48" height="48" />
          <button type="button" class="btn" :aria-label="iconPath ? 'Change app icon…' : 'Choose app icon…'" :aria-describedby="iconError ? 'np-icon-hint icon-err' : 'np-icon-hint'" @click="chooseIcon">{{ iconPath ? "Change…" : "Choose…" }}</button>
          <button v-if="iconPath" type="button" class="btn" aria-label="Remove app icon" @click="clearIcon">Remove</button>
        </div>
        <p id="np-icon-hint" class="muted icon-hint">PNG, JPEG or WebP at least 256 × 256, or SVG. You can change it later from the project.</p>
        <p v-if="iconError" id="icon-err" class="field-error">{{ iconError }}</p>
      </div>

      <label class="check"><input v-model="initGit" type="checkbox" /> Initialize Git repository</label>
      <div class="gh">
        <label class="check"><input v-model="createGh" type="checkbox" :disabled="!initGit" :aria-describedby="gh_hint ? 'np-gh-hint' : undefined" /> Also create a private GitHub repository</label>
        <p v-if="gh_hint" id="np-gh-hint" class="muted hint">{{ gh_hint }}</p>
      </div>

      <div v-if="!isGodot" class="gh">
        <label class="check"><input v-model="database" type="checkbox" aria-describedby="np-db-hint" /> Store data in a database (SQLite)</label>
        <p id="np-db-hint" class="muted hint">For apps that save things like scores, notes or settings</p>
      </div>

      <div role="alert" class="alert">
        <p v-for="e in otherErrors" :key="e.message" class="field-error">{{ e.message }}</p>
        <p v-if="message" class="field-error">{{ message }}</p>
      </div>

      <div class="actions">
        <button type="button" class="btn" @click="emit('close')">Cancel</button>
        <button type="submit" class="btn primary" :disabled="!canCreate" :aria-busy="busy">Create</button>
      </div>
    </form>
  </Modal>
</template>

<style scoped>
.field { margin-bottom: 12px; }
label, .label { display: block; font-weight: 600; margin-bottom: 4px; }
.row { display: flex; gap: 8px; }
.target { margin: -6px 0 12px; overflow-wrap: anywhere; }
.kinds { border: 0; padding: 0; margin: 0 0 12px; }
.kind { display: flex; align-items: flex-start; gap: 8px; font-weight: 400; padding: 8px 10px; margin-bottom: 6px; border: 1px solid var(--border, #d0d4dc); border-radius: 8px; cursor: pointer; }
.kind.on { border-color: var(--accent, #3b6fd8); }
.kind input { margin-top: 3px; }
.kind-text { display: flex; flex-direction: column; gap: 2px; }
.kind-name { font-weight: 600; }
.kind-hint, .kind-stack { font-size: 13px; }
.warn { margin: 4px 0 0; font-size: 13px; color: var(--warn, #9a6700); }
.check { display: flex; align-items: center; gap: 8px; font-weight: 400; margin-bottom: 12px; }
.gh .check { margin-bottom: 4px; }
.hint { margin: 0 0 12px 24px; font-size: 13px; }
.icon-row { align-items: center; }
.icon-preview { flex: none; object-fit: contain; }
.desc-hint { margin: 4px 0 0; font-size: 13px; }
.icon-hint { margin: 4px 0 0; font-size: 13px; }
.alert { min-height: 1.4em; }
.alert p { margin: 0; }
.actions { display: flex; justify-content: flex-end; gap: 8px; margin-top: 8px; }
</style>
