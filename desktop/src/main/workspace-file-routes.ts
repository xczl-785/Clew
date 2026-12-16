import type { DesktopAPI } from "../shared.ts";
import {
  openReviewFile,
  reviewFiles,
  reviewPatch,
} from "./workspace-review.ts";
import {
  listWorkspaceFiles,
  previewWorkspaceFile,
  searchWorkspaceFiles,
  workspaceRevealPath,
} from "./workspace-files.ts";

type WorkspaceFileRoutes = Pick<
  DesktopAPI,
  | "openReviewFile"
  | "reviewFiles"
  | "reviewPatch"
  | "workspaceFilesList"
  | "workspaceFilesSearch"
  | "workspaceFilesPreview"
  | "workspaceFilesReveal"
>;

export function createWorkspaceFileRoutes({
  projectPath,
  text,
  withWorkspaceFiles,
  showItemInFolder,
}: {
  projectPath: (id: unknown) => string;
  text: (value: unknown, max?: number) => string;
  withWorkspaceFiles: <T>(
    id: unknown,
    run: (root: string) => Promise<T>,
  ) => Promise<T>;
  showItemInFolder: (location: string) => void;
}): WorkspaceFileRoutes {
  let fileSearch: AbortController | undefined;
  return {
    reviewFiles: (k) => reviewFiles(projectPath(k)),
    reviewPatch: (k, file) => reviewPatch(projectPath(k), text(file, 4096)),
    openReviewFile: (k, file) =>
      openReviewFile(projectPath(k), text(file, 4096)),
    workspaceFilesList: (k, dir) =>
      withWorkspaceFiles(k, (root) =>
        listWorkspaceFiles(root, dir === "" ? dir : text(dir, 4096)),
      ),
    workspaceFilesSearch: async (k, q) => {
      const query = text(q, 256);
      fileSearch?.abort();
      const current = new AbortController();
      fileSearch = current;
      try {
        return await withWorkspaceFiles(k, (root) =>
          searchWorkspaceFiles(root, query, current.signal),
        );
      } finally {
        if (fileSearch === current) fileSearch = undefined;
      }
    },
    workspaceFilesPreview: (k, file) =>
      withWorkspaceFiles(k, (root) =>
        previewWorkspaceFile(root, text(file, 4096)),
      ),
    workspaceFilesReveal: async (k, file) => {
      const location = await withWorkspaceFiles(k, (root) =>
        workspaceRevealPath(root, text(file, 4096)),
      );
      showItemInFolder(location);
    },
  };
}
