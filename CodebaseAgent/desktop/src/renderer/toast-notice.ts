/** Local presentation only. Error/approval owners are not enrolled in expiry. */
export type ToastNotice = {
  id: number;
  text: string;
  lifetime: "transient" | "persistent";
};
let nextId = 0;
export function toastNotice(
  text: string,
  lifetime: ToastNotice["lifetime"] = "transient",
): ToastNotice {
  return { id: ++nextId, text, lifetime };
}
export function dismissToastNotice(current: ToastNotice | null, id: number) {
  return current?.id === id ? null : current;
}
export function scheduleToastDismissal(
  notice: ToastNotice | null,
  dismiss: (id: number) => void,
) {
  if (!notice || notice.lifetime === "persistent") return;
  const timer = setTimeout(() => dismiss(notice.id), 5000);
  return () => clearTimeout(timer);
}
