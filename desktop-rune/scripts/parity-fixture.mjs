// Synthetic conversation, shared verbatim by both real-window replay drivers.
export const question = "Review this workspace.\n请检查这个项目。";
export const answer = 'The project is ready to review.\n\n```rust\nfn main() { println!("Hello"); }\n```';
export const longQuestion = "QA: show the long review fixture.";
export const longAnswer = Array.from({length: 24}, (_, i) =>
  `### Review item ${i + 1}\n\nRead this **workspace** entry and its exact patch. 查看验证项 ${i + 1}。`
).join("\n\n") + "\n\n" + answer;
