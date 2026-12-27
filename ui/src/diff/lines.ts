export type DiffLine = {
  kind: "same" | "add" | "remove";
  text: string;
  oldLine?: number;
  newLine?: number;
};

export interface DiffResult {
  lines: DiffLine[];
  truncated: boolean;
}

const MAX_LINES = 2000;

function splitLines(text: string | undefined): string[] {
  if (!text) return [];
  return text.split("\n");
}

export function computeLineDiff(
  oldText: string | undefined,
  newText: string,
): DiffResult {
  const oldLines = splitLines(oldText);
  const newLines = splitLines(newText);

  if (oldLines.length > MAX_LINES || newLines.length > MAX_LINES) {
    return { lines: [], truncated: true };
  }

  // The backtracking walk below always consumes equal leading lines first, so
  // skipping the common prefix up front keeps the result identical while
  // shrinking the O(n*m) table to the changed tail. Without this, a one-line
  // edit near the end of a 2000-line file builds a 4M-cell table on every
  // render of the view (and a streaming reply re-renders the transcript often
  // enough to starve the whole UI thread).
  let prefix = 0;
  const shortest = Math.min(oldLines.length, newLines.length);
  while (prefix < shortest && oldLines[prefix] === newLines[prefix]) {
    prefix += 1;
  }

  const lines: DiffLine[] = [];
  for (let index = 0; index < prefix; index += 1) {
    lines.push({
      kind: "same",
      text: oldLines[index],
      oldLine: index + 1,
      newLine: index + 1,
    });
  }

  const oldCount = oldLines.length - prefix;
  const newCount = newLines.length - prefix;
  if (oldCount > 0 && newCount > 0) {
    // Int32Array rows: a quarter of the memory of boxed number arrays and far
    // friendlier to the CPU cache.
    const table: Int32Array[] = Array.from(
      { length: oldCount + 1 },
      () => new Int32Array(newCount + 1),
    );
    for (let oldIndex = oldCount - 1; oldIndex >= 0; oldIndex -= 1) {
      for (let newIndex = newCount - 1; newIndex >= 0; newIndex -= 1) {
        table[oldIndex][newIndex] =
          oldLines[prefix + oldIndex] === newLines[prefix + newIndex]
            ? table[oldIndex + 1][newIndex + 1] + 1
            : Math.max(
                table[oldIndex + 1][newIndex],
                table[oldIndex][newIndex + 1],
              );
      }
    }

    let oldIndex = 0;
    let newIndex = 0;
    while (oldIndex < oldCount && newIndex < newCount) {
      if (oldLines[prefix + oldIndex] === newLines[prefix + newIndex]) {
        lines.push({
          kind: "same",
          text: oldLines[prefix + oldIndex],
          oldLine: prefix + oldIndex + 1,
          newLine: prefix + newIndex + 1,
        });
        oldIndex += 1;
        newIndex += 1;
      } else if (
        table[oldIndex + 1][newIndex] >= table[oldIndex][newIndex + 1]
      ) {
        lines.push({
          kind: "remove",
          text: oldLines[prefix + oldIndex],
          oldLine: prefix + oldIndex + 1,
        });
        oldIndex += 1;
      } else {
        lines.push({
          kind: "add",
          text: newLines[prefix + newIndex],
          newLine: prefix + newIndex + 1,
        });
        newIndex += 1;
      }
    }

    while (oldIndex < oldCount) {
      lines.push({
        kind: "remove",
        text: oldLines[prefix + oldIndex],
        oldLine: prefix + oldIndex + 1,
      });
      oldIndex += 1;
    }

    while (newIndex < newCount) {
      lines.push({
        kind: "add",
        text: newLines[prefix + newIndex],
        newLine: prefix + newIndex + 1,
      });
      newIndex += 1;
    }
  } else {
    for (let index = 0; index < oldCount; index += 1) {
      lines.push({
        kind: "remove",
        text: oldLines[prefix + index],
        oldLine: prefix + index + 1,
      });
    }
    for (let index = 0; index < newCount; index += 1) {
      lines.push({
        kind: "add",
        text: newLines[prefix + index],
        newLine: prefix + index + 1,
      });
    }
  }

  return { lines, truncated: false };
}
