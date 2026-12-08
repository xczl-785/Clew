// State-only waits do not open a menu or navigate away from the active thread.
export function releaseState(page, state) {
  return page.locator(
    state
      ? `.conversation[data-session-release="${state}"]`
      : ".conversation[data-session-release]",
  );
}

export function currentThreadMenu(page) {
  return page.locator(".nav-thread-wrap.active > .nav-thread-more");
}

const sidebarToggle = (page) => page.locator(".sidebar-toggle");
export async function openThreadMenu(page) {
  const sidebar = sidebarToggle(page);
  if ((await sidebar.getAttribute("aria-expanded")) !== "true")
    await sidebar.click();
  const project = page.locator(
    '.nav-project-row[aria-current="true"][aria-expanded="false"]',
  );
  if (await project.isVisible()) await project.click();
  const trigger = currentThreadMenu(page);
  await trigger.click();
  return trigger;
}

export async function releaseSession(page) {
  const sidebar = sidebarToggle(page);
  const wasOpen = (await sidebar.getAttribute("aria-expanded")) === "true";
  await openThreadMenu(page);
  await page
    .locator(".nav-thread-menu")
    .getByRole("menuitem", {
      name: /^(释放会话|釋放對話|Release conversation)$/,
    })
    .click();
  if (!wasOpen) await sidebar.click();
}
