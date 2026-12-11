// Deliberately isolated sample content: never imported by the production renderer.
export type Note = {
  id: number;
  target: string;
  tag: string;
  label: string;
  text: string;
  version: number;
};
export const targets: Record<string, { tag: string; label: string }> = {
  heading: { tag: "h1", label: "Agent 操控实验室" },
  counter: { tag: "button", label: "计数加一" },
  nickname: { tag: "input", label: "输入测试昵称" },
  submit: { tag: "button", label: "显示昵称" },
  details: { tag: "summary", label: "展开隐藏说明" },
  card: { tag: "section", label: "按钮测试" },
};
export const exampleNotes: Note[] = [
  {
    id: 1,
    target: "counter",
    ...targets.counter,
    text: "按钮增加一点圆角，主操作更突出一些。",
    version: 1,
  },
  {
    id: 2,
    target: "nickname",
    ...targets.nickname,
    text: "这里补充输入提示，并与上方按钮对齐。",
    version: 1,
  },
];
