const openBoxSaves = new Map<string, () => Promise<boolean>>();
const savesInFlight = new Map<string, Promise<boolean>>();

export function registerEditBox(runId: string, index: number, save: () => Promise<boolean>): () => void {
  const key = `${runId}:${index}`;
  openBoxSaves.set(key, save);
  return () => { if (openBoxSaves.get(key) === save) openBoxSaves.delete(key); };
}

export function saveEdit(runId: string, index: number): Promise<boolean> {
  const key = `${runId}:${index}`;
  const save = openBoxSaves.get(key);
  if (!save) return Promise.resolve(true);
  let going = savesInFlight.get(key);
  if (!going) {
    going = save().finally(() => savesInFlight.delete(key));
    savesInFlight.set(key, going);
  }
  return going;
}

export const savingEdit = (runId: string, index: number): boolean => savesInFlight.has(`${runId}:${index}`);
