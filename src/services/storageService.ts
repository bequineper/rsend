import { MOCK_FILES } from "../data/mockData";
import type { FileItem, SortDirection, SortField } from "../types";

export interface IStorageService {
  listFolder(accountId: string, folderId: string): FileItem[];
  getBreadcrumbs(accountId: string, folderId: string): { id: string; name: string }[];
  sortAndFilter(
    items: FileItem[],
    searchQuery: string,
    sortField: SortField,
    sortDirection: SortDirection,
  ): FileItem[];
}

export class MockStorageService implements IStorageService {
  listFolder(accountId: string, folderId: string): FileItem[] {
    const all = MOCK_FILES[accountId] ?? [];
    return all.filter((item) => item.parentId === folderId);
  }

  getBreadcrumbs(accountId: string, folderId: string): { id: string; name: string }[] {
    const crumbs: { id: string; name: string }[] = [{ id: "root", name: "Raiz" }];
    if (folderId === "root") return crumbs;

    const all = MOCK_FILES[accountId] ?? [];
    const chain: { id: string; name: string }[] = [];
    let current = all.find((f) => f.id === folderId);
    while (current) {
      chain.unshift({ id: current.id, name: current.name });
      if (current.parentId === "root") break;
      current = all.find((f) => f.id === current?.parentId);
    }
    return [...crumbs, ...chain];
  }

  sortAndFilter(
    items: FileItem[],
    searchQuery: string,
    sortField: SortField,
    sortDirection: SortDirection,
  ): FileItem[] {
    const q = searchQuery.trim().toLowerCase();
    const filtered = q
      ? items.filter((item) => item.name.toLowerCase().includes(q))
      : [...items];

    filtered.sort((a, b) => {
      if (a.isFolder !== b.isFolder) return a.isFolder ? -1 : 1;
      let cmp = 0;
      switch (sortField) {
        case "name":
          cmp = a.name.localeCompare(b.name, "pt-BR");
          break;
        case "size":
          cmp = a.sizeBytes - b.sizeBytes;
          break;
        case "kind":
          cmp = a.kind.localeCompare(b.kind);
          break;
        case "date":
          cmp = a.modifiedAt.localeCompare(b.modifiedAt);
          break;
      }
      return sortDirection === "asc" ? cmp : -cmp;
    });

    return filtered;
  }
}

export const storageService = new MockStorageService();
