import { mount } from "@vue/test-utils";
import { expect, it } from "vitest";
import DesignPagePanel from "./DesignPagePanel.vue";

it("updates capacity for fixed pages and hides it on rolls", async () => {
  const list = { mode: "list" as const, header_mm: 15, row_mm: 49, footer_mm: 11, footer: "every_page" as const, roll: false };
  const panel = mount(DesignPagePanel, {
    props: {
      t: { width_mm: 60, height_mm: 75, elements: [], sample: {} },
      list, quickSizes: [], footerOptions: [],
    },
    global: { stubs: { AutocompleteField: true } },
  });
  const status = () => panel.get('[role="status"]').text();
  expect(status()).toBe("1 item per page · 0 mm remaining");
  await panel.setProps({ list: { ...list, row_mm: 16 } });
  expect(status()).toBe("3 items per page · 1 mm remaining");
  await panel.setProps({ list: { ...list, row_mm: 15, footer: "last_page" } });
  expect(status()).toContain("4 items per page. The footer fits with up to 3 items");
  await panel.setProps({ list: { ...list, row_mm: 50 } });
  expect(status()).toContain("don’t fit");
  await panel.setProps({ list: { ...list, roll: true } });
  expect(panel.find('[role="status"]').exists()).toBe(false);
  panel.unmount();
});
