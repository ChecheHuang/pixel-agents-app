import { createExtensionStore } from './extensionApi.js';
import { characterMugshots } from './office/preview/mugshots.js';
import { createPreviewStage } from './office/preview/previewStage.js';
import { gpuRenderer } from './terminal/gpuRenderer.js';
import { transport } from './transport/index.js';

/**
 * The page's one extension store, published as `window.__pixelAgents` at
 * module load so a host script that runs before the app's first render already
 * finds the API (its state is null until then).
 */

export const extensionStore = createExtensionStore(
  transport,
  gpuRenderer,
  createPreviewStage,
  characterMugshots,
);

if (typeof window !== 'undefined') window.__pixelAgents = extensionStore.api;
