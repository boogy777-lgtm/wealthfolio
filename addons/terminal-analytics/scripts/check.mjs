// Typecheck the package against the exact host checkout, without installing
// a second independent set of React / SDK / chart versions in the add-on.
import { resolve, join } from 'node:path';
import { mkdirSync, writeFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
const host = resolve(process.argv[2] || '../fork');
const modules = join(host, 'apps/frontend/node_modules');
const paths = {
  'react': [join(modules,'@types/react/index.d.ts')],
  'react/*': [join(modules,'@types/react/*')],
  '@wealthfolio/*': [join(host,'packages/*/dist/src/index.d.ts')],
};
for (const name of ['@tanstack/react-query','lucide-react','recharts']) paths[name]=[join(modules,name)];
mkdirSync('dist', { recursive:true });
writeFileSync('dist/tsconfig.check.json',JSON.stringify({
  compilerOptions:{strict:true, target:'ES2022',module:'ESNext',moduleResolution:'Bundler',
    skipLibCheck:true,jsx:'react-jsx',resolveJsonModule:true,allowImportingTsExtensions:true,
    noEmit:true,types:[],paths},
  include:['../src/**/*.ts','../src/**/*.tsx']
}));
execFileSync(join(host,'node_modules/.bin/tsc'),[ '-p','dist/tsconfig.check.json'], {stdio:'inherit'});
