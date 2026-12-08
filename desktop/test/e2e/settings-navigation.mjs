// Native Desktop tests can capture old modal and current full-page settings
// with the same fixture. A real category is selected only for the new route.
export function settingsSurface(page) {
  return page
    .getByTestId("settings-page")
    .or(page.getByRole("dialog", { name: "设置", exact: true }));
}

export async function settingsSection(page, label) {
  const settings = settingsSurface(page);
  await settings.waitFor();
  const category = settings.getByRole("tab", { name: label, exact: true });
  if (await category.count()) {
    if ((await category.getAttribute("aria-selected")) !== "true")
      await category.click();
  }
  return settings;
}
