import { build } from 'esbuild';
import { resolve, join } from 'node:path';
import { readFileSync } from 'node:fs';

export async function bundleHost(repo, input='tests/host-entry.tsx') {
  const frontend = resolve(repo, 'apps/frontend');
  const src = resolve(frontend, 'src');
  const result = await build({
    stdin:{contents:readFileSync(input,'utf8'), resolveDir:frontend,loader:'tsx'},
    bundle: true, minify:true, platform:'browser', format:'esm', jsx:'automatic',
    target:'chrome125', write:false, outfile:'host.js',
    define: { 'import.meta.env': JSON.stringify({DEV:false,PROD:true,BASE_URL:'/'}), __BUILD_TARGET__: '"tauri"', 'process.env.NODE_ENV':'"production"' },
    alias: {
      '@wealthfolio/addon-sdk':resolve(repo,'packages/addon-sdk/src'),
      '@wealthfolio/ui':resolve(repo,'packages/ui/src'),
      '@/adapters':join(src,'adapters/tauri'), '#platform':join(src,'adapters/tauri/core'), '@':src
    },
    plugins: [{
      name:'test-environment',
      setup(b) {
        b.onResolve({filter:/\.html\?raw$/}, args=>({namespace:'html',path:resolve(args.resolveDir,args.path.split('?')[0])}));
        b.onLoad({filter:/.*/,namespace:'html'}, args=>({contents:readFileSync(args.path,'utf8'),loader:'text'}));
        // No service outside add-on UI. No brokerage or Connect provider is mounted.
        b.onResolve({filter:/^@\/features\/(wealthfolio-connect\/hooks|profiles\/mobile-profile-menu)$/}, args=>({namespace:'stub',path:args.path}));
        b.onLoad({filter:/.*/,namespace:'stub'}, ()=>({contents:'export function useAggregatedSyncStatus(){return {status:"not_connected"}}; export function MobileProfileMenu(){return null}'}));
      }
    }],
    loader: {'.svg':'dataurl','.png':'dataurl','.woff2':'dataurl'},
  });
  return result.outputFiles.find(file=>file.path.endsWith('.js')).contents;
}
