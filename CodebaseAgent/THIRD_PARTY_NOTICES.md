# Protocol and behavior references

The SIWC investigation and independent equivalence experiment reference
`badlogic/pi-mono` at commit `7d75a0e3eb273dff753d49c066ea29fbe7b3b6f6`,
especially `packages/ai/src/api/openai-responses.ts` and
`packages/ai/src/api/openai-responses-shared.ts`.

Production `src/model/siwc.rs` implements the application-owned contract derived
from that behavior investigation and the public OpenAI SIWC protocol. It reuses
CodebaseAgent's Responses state validation and SSE machinery. It does not depend
on or embed the complete experimental port, Pi application, or OpenAI DevKit.
The frozen experimental source and its own notices remain in the local lab.

Upstream license notice:

MIT License

Copyright (c) 2025 Mario Zechner

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
