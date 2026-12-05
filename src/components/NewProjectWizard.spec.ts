import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";

const { commands } = vi.hoisted(() => ({ commands: {} as Record<string, ReturnType<typeof vi.fn>> }));
vi.mock("../bindings", () => ({ commands }));
const openDialog = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: openDialog }));

import { err, mockCommands, ok, project } from "../test-helpers";
import { useSettingsStore } from "../stores/settings";
import { useNavStore } from "../stores/nav";
import { useToastStore } from "../stores/toast";
import { planPrompt } from "../lib/plan";
import NewProjectWizard from "./NewProjectWizard.vue";

function setup() {
  const pinia = createPinia();
  setActivePinia(pinia);
  useSettingsStore().settings = { defaultProjectsDir: "/home/u/Projects", toolOverrides: {} };
  return mount(NewProjectWizard, { global: { plugins: [pinia] }, attachTo: document.body });
}
const settle = async () => {
  await vi.advanceTimersByTimeAsync(350);
  await flushPromises();
};
const createBtn = (w: ReturnType<typeof setup>) => w.get("button[type=submit]");

beforeEach(() => {
  vi.useFakeTimers();
  document.body.innerHTML = "";
  Object.assign(commands, mockCommands());
  commands.validateNewProject!.mockImplementation(() => ok([]));
  commands.listProjects!.mockImplementation(() => ok([]));
});

describe("NewProjectWizard", () => {
  it("derives the slug from the name until the slug is edited", async () => {
    const w = setup();
    const slug = w.get<HTMLInputElement>("#np-slug");
    await w.get("#np-name").setValue("My Cool App");
    expect(slug.element.value).toBe("my-cool-app");
    expect(w.text()).toContain("Will create: /home/u/Projects/my-cool-app");

    await slug.setValue("custom");
    await w.get("#np-name").setValue("Another Name");
    expect(slug.element.value).toBe("custom");
  });

  it("shows a field error next to its field and disables Create", async () => {
    commands.validateNewProject!.mockImplementation(() => ok([{ field: "slug", message: "Slug already used" }]));
    const w = setup();
    await w.get("#np-name").setValue("Notes");
    await settle();

    const msg = w.get("#slug-err");
    expect(msg.text()).toBe("Slug already used");
    expect(w.get("#np-slug").attributes("aria-describedby")).toContain("slug-err");
    expect(w.find("#name-err").exists()).toBe(false);
    expect(createBtn(w).attributes("disabled")).toBeDefined();
  });

  it("creates, refreshes the list and closes", async () => {
    commands.createProject!.mockImplementation(() => ok(project()));
    const w = setup();
    await w.get("#np-name").setValue("Notes");
    await settle();
    expect(createBtn(w).attributes("disabled")).toBeUndefined();

    await w.get("form").trigger("submit");
    await flushPromises();

    expect(commands.createProject).toHaveBeenCalledWith(
      expect.objectContaining({ name: "Notes", parentDir: "/home/u/Projects", initGit: true, identifier: null }),
    );
    expect(commands.listProjects).toHaveBeenCalled();
    expect(w.emitted("close")).toBeTruthy();
    expect(w.emitted("created")![0]).toEqual([project()]);
  });

  it("empty description: no handoff, request has no description", async () => {
    commands.createProject!.mockImplementation(() => ok(project()));
    const w = setup();
    await w.get("#np-name").setValue("Notes");
    await settle();
    await w.get("form").trigger("submit");
    await flushPromises();
    expect(useNavStore().composerHandoff).toBeNull();
    expect(Object.keys(commands.createProject!.mock.calls[0]![0])).not.toContain("description");
  });

  it("filled description: opens Chat in Plan first with the plan prompt", async () => {
    commands.createProject!.mockImplementation(() => ok(project()));
    const w = setup();
    await w.get("#np-name").setValue("Notes");
    await w.get("#np-desc").setValue("a maze game");
    await settle();
    await w.get("form").trigger("submit");
    await flushPromises();
    const nav = useNavStore();
    expect(nav.composerHandoff).toEqual({ projectId: "p1", text: planPrompt("a maze game"), mode: "plan" });
    expect(nav.projectId).toBe("p1");
    expect(nav.tab).toBe("chat");
  });

  it("database box is unticked by default and sent as false", async () => {
    commands.createProject!.mockImplementation(() => ok(project()));
    const w = setup();
    const box = w.get<HTMLInputElement>("#np-db-hint").element.previousElementSibling!.querySelector("input")!;
    expect(box.checked).toBe(false);
    expect(w.get("#np-db-hint").text()).toBe("For apps that save things like scores, notes or settings");
    await w.get("#np-name").setValue("Notes");
    await settle();
    await w.get("form").trigger("submit");
    await flushPromises();
    expect(commands.createProject).toHaveBeenCalledWith(expect.objectContaining({ database: false }));
  });

  it("app icon: shows the preview of a picked picture and sends it; Remove takes it out", async () => {
    commands.createProject!.mockImplementation(() => ok(project()));
    commands.previewIcon!.mockImplementation(() => ok("data:image/png;base64,PRE"));
    const w = setup();
    expect(w.find("img.icon-preview").exists()).toBe(false);
    openDialog.mockResolvedValueOnce("/pics/logo.svg");
    await w.get("button[aria-label='Choose app icon…']").trigger("click");
    await flushPromises();
    expect(commands.previewIcon).toHaveBeenCalledWith("/pics/logo.svg");
    expect(w.get("img.icon-preview").attributes("src")).toBe("data:image/png;base64,PRE");
    await w.get("#np-name").setValue("Notes");
    await settle();
    await w.get("form").trigger("submit");
    await flushPromises();
    expect(commands.createProject).toHaveBeenCalledWith(expect.objectContaining({ icon: "/pics/logo.svg" }));

    const w2 = setup();
    openDialog.mockResolvedValueOnce("/pics/logo.png");
    await w2.get("button[aria-label='Choose app icon…']").trigger("click");
    await flushPromises();
    await w2.get("button[aria-label='Remove app icon']").trigger("click");
    expect(w2.find("img.icon-preview").exists()).toBe(false);
    await w2.get("#np-name").setValue("Notes2");
    await settle();
    await w2.get("form").trigger("submit");
    await flushPromises();
    expect(commands.createProject).toHaveBeenLastCalledWith(expect.objectContaining({ icon: null }));
  });

  it("app icon: a refused picture shows why and keeps no icon", async () => {
    commands.previewIcon!.mockImplementation(() => err("This image is 64 × 64 pixels. Pick one at least 256 × 256."));
    const w = setup();
    openDialog.mockResolvedValueOnce("/pics/tiny.png");
    await w.get("button[aria-label='Choose app icon…']").trigger("click");
    await flushPromises();
    expect(w.get("#icon-err").text()).toBe("This image is 64 × 64 pixels. Pick one at least 256 × 256.");
    expect(w.find("img.icon-preview").exists()).toBe(false);
    expect(w.find("button[aria-label='Remove app icon']").exists()).toBe(false);
  });

  it("kind: App by default; a three.js game is sent with its kind and keeps the database box", async () => {
    commands.createProject!.mockImplementation(() => ok(project({ kind: "threeGame" })));
    const w = setup();
    const radio = (k: string) => w.get<HTMLInputElement>(`input[name=np-kind][value=${k}]`);
    expect(radio("app").element.checked).toBe(true);
    expect(w.text()).toContain("What should this app do?");
    await radio("threeGame").setValue(true);
    expect(w.text()).toContain("What should this game be?");
    expect(w.find("#np-db-hint").exists()).toBe(true);
    await w.get("#np-name").setValue("Space Run");
    await settle();
    expect(commands.validateNewProject).toHaveBeenLastCalledWith(expect.objectContaining({ kind: "threeGame" }));
    await w.get("form").trigger("submit");
    await flushPromises();
    expect(commands.createProject).toHaveBeenCalledWith(expect.objectContaining({ kind: "threeGame" }));
  });

  it("kind: a Godot game hides the database box, never sends one and warns when Godot is missing", async () => {
    commands.createProject!.mockImplementation(() => ok(project({ kind: "godotGame", templateId: "godot" })));
    commands.runDoctor!.mockImplementation(() =>
      ok({ shell: {}, tools: [{ id: "godot", name: "Godot 4", state: "missing", hint: "install" }], graphics: {}, warnings: [], checkedAt: 0 }),
    );
    const w = setup();
    await w.get<HTMLInputElement>("#np-db-hint").element.previousElementSibling!.querySelector("input")!.click();
    await w.get<HTMLInputElement>("input[name=np-kind][value=godotGame]").setValue(true);
    await flushPromises();
    expect(w.find("#np-db-hint").exists()).toBe(false);
    expect(commands.runDoctor).toHaveBeenCalledWith(false);
    expect(w.text()).toContain("Godot isn't installed");
    await w.get("#np-name").setValue("Cave Quest");
    await settle();
    await w.get("form").trigger("submit");
    await flushPromises();
    expect(commands.createProject).toHaveBeenCalledWith(expect.objectContaining({ kind: "godotGame", database: false }));
  });

  it("sends database: true when ticked", async () => {
    commands.createProject!.mockImplementation(() => ok(project()));
    const w = setup();
    await w.get<HTMLInputElement>("#np-db-hint").element.previousElementSibling!.querySelector("input")!.click();
    await w.get("#np-name").setValue("Notes");
    await settle();
    await w.get("form").trigger("submit");
    await flushPromises();
    expect(commands.createProject).toHaveBeenCalledWith(expect.objectContaining({ database: true }));
  });

  it("does not create twice on a double submit", async () => {
    commands.createProject!.mockImplementation(() => ok(project()));
    const w = setup();
    await w.get("#np-name").setValue("Notes");
    await settle();
    await w.get("form").trigger("submit");
    await w.get("form").trigger("submit");
    await flushPromises();
    expect(commands.createProject).toHaveBeenCalledTimes(1);
  });

  it("shows fieldErrors from a failed create inline and the message in the alert", async () => {
    commands.createProject!.mockImplementation(() =>
      err("Could not create project", [{ field: "parentDir", message: "Folder is not writable" }]),
    );
    const w = setup();
    await w.get("#np-name").setValue("Notes");
    await settle();
    await w.get("form").trigger("submit");
    await flushPromises();

    expect(w.get("#parentDir-err").text()).toBe("Folder is not writable");
    expect(w.get("[role=alert]").text()).toContain("Could not create project");
    expect(w.emitted("close")).toBeFalsy();
  });
});

describe("NewProjectWizard GitHub checkbox", () => {
  const boxes = (w: ReturnType<typeof setup>) => w.findAll<HTMLInputElement>("input[type=checkbox]");
  const signedIn = () => ok({ kind: "signedIn", login: "stefan", gitProtocol: "https" });
  const fillAndCreate = async (w: ReturnType<typeof setup>) => {
    await w.get("#np-name").setValue("Notes");
    await settle();
    await w.get("form").trigger("submit");
    await flushPromises();
  };

  it("is off by default, disabled with 'Needs Git' when Git is off", async () => {
    const w = setup();
    await flushPromises();
    const [git, hub] = boxes(w);
    expect(hub!.element.checked).toBe(false);
    expect(w.text()).toContain("Also create a private GitHub repository");
    await git!.setValue(false);
    expect(hub!.attributes("disabled")).toBeDefined();
    expect(w.text()).toContain("Needs Git");
  });

  it("shows 'as <login>' when signed in and 'sign in' hint when signed out and ticked", async () => {
    commands.githubAuthStatus!.mockImplementation(signedIn);
    let w = setup();
    await flushPromises();
    expect(w.text()).toContain("as stefan");
    document.body.innerHTML = "";
    commands.githubAuthStatus!.mockImplementation(() => ok({ kind: "signedOut" }));
    w = setup();
    await flushPromises();
    expect(w.text()).not.toContain("You'll sign in");
    await boxes(w)[1]!.setValue(true);
    expect(w.text()).toContain("You'll sign in on the project's GitHub tab");
  });

  it("signed in: sends createGithub, creates the repo after the project", async () => {
    commands.githubAuthStatus!.mockImplementation(signedIn);
    commands.createProject!.mockImplementation(() => ok(project()));
    commands.githubCreateRepo!.mockImplementation(() => ok({}));
    const w = setup();
    await flushPromises();
    await boxes(w)[1]!.setValue(true);
    await fillAndCreate(w);
    expect(commands.createProject).toHaveBeenCalledWith(expect.objectContaining({ createGithub: { name: "notes", private: true, description: null } }));
    expect(commands.githubCreateRepo).toHaveBeenCalledWith("p1", "notes", true, null);
    expect(w.emitted("close")).toBeTruthy();
  });

  it("failure keeps the project, toasts and opens the GitHub tab", async () => {
    commands.githubAuthStatus!.mockImplementation(signedIn);
    commands.createProject!.mockImplementation(() => ok(project()));
    commands.githubCreateRepo!.mockImplementation(() => Promise.resolve({ status: "error", error: { kind: "nameTaken" } }));
    const w = setup();
    await flushPromises();
    await boxes(w)[1]!.setValue(true);
    await fillAndCreate(w);
    expect(w.emitted("created")).toBeTruthy();
    expect(useToastStore().current?.text).toBe("You already have a repository named notes.");
    expect(useNavStore().projectId).toBe("p1");
    expect(useNavStore().tab).toBe("github");
  });

  it("signed out: no repo call, opens the project on the GitHub tab", async () => {
    commands.createProject!.mockImplementation(() => ok(project()));
    const w = setup();
    await flushPromises();
    await boxes(w)[1]!.setValue(true);
    await fillAndCreate(w);
    expect(commands.githubCreateRepo).not.toHaveBeenCalled();
    expect(useNavStore().tab).toBe("github");
  });

  it("unticked sends no createGithub and stays on the dashboard", async () => {
    commands.createProject!.mockImplementation(() => ok(project()));
    const w = setup();
    await flushPromises();
    await fillAndCreate(w);
    expect(commands.createProject).toHaveBeenCalledWith(expect.objectContaining({ createGithub: null }));
    expect(useNavStore().projectId).toBeNull();
  });
});
