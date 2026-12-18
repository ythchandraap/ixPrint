import { flushPromises, mount } from "@vue/test-utils";
import { afterEach, expect, it, vi } from "vitest";
import { confirm } from "@tauri-apps/plugin-dialog";
import { api, type Config } from "@/shared/api";
import ApiTab from "./ApiTab.vue";

vi.mock("@tauri-apps/plugin-dialog", () => ({ confirm: vi.fn() }));

const config: Config = {
  version: 2,
  server_port: 18032,
  bridge_enabled: true,
  lan_access: false,
  require_token: true,
  allowed_origins: [],
  tokens: [],
  presets: {},
  preset_drafts: {},
  preset_previous: {},
  shared_presets: [],
  preset_list_endpoint_enabled: false,
  history_retention_days: 30,
};

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
});

it("refreshes paired origins and revokes only the confirmed site", async () => {
  vi.useFakeTimers();
  const origin = "http://localhost:5173";
  vi.spyOn(api, "tokenUsage").mockResolvedValue({});
  vi.spyOn(api, "connectedApps").mockResolvedValueOnce([]).mockResolvedValue([origin, "http://localhost:3000"]);
  const revoke = vi.spyOn(api, "revokeApp").mockResolvedValue();
  vi.mocked(confirm).mockResolvedValueOnce(false).mockResolvedValueOnce(true);
  const wrapper = mount(ApiTab, { props: { config, localIp: "127.0.0.1" } });
  await flushPromises();
  expect(wrapper.text()).not.toContain(origin);
  await vi.advanceTimersByTimeAsync(5000);
  const button = wrapper.get(`[aria-label="Revoke access for ${origin}"]`);
  await button.trigger("click");
  await flushPromises();
  expect(revoke).not.toHaveBeenCalled();
  await button.trigger("click");
  await flushPromises();
  expect(revoke).toHaveBeenCalledWith(origin);
  expect(wrapper.text()).not.toContain(origin);
  expect(wrapper.text()).toContain("http://localhost:3000");
  wrapper.unmount();
});
