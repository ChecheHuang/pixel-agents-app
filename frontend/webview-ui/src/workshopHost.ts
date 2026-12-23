// The workshop (the Tauri desktop app this UI ships in) exposes its Rust commands on the page.
// In a plain browser — the phone, a shared link — there is no host and these stay null, so a
// feature that needs one simply is not offered.

type Invoke = (command: string, args?: Record<string, unknown>) => Promise<unknown>;

const invoke: Invoke | null =
  (window as { __TAURI_INTERNALS__?: { invoke?: Invoke } }).__TAURI_INTERNALS__?.invoke ?? null;

/** The system's folder dialog; resolves null when cancelled. Null itself where there is no host. */
export const pickFolder: (() => Promise<string | null>) | null = invoke
  ? async () => ((await invoke('pick_folder')) as string | null) ?? null
  : null;

/** True inside the workshop: the buttons whose menus its scripts own are drawn only there. */
export const isWorkshop = invoke !== null;
