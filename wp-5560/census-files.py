import subprocess,re,os,glob
R='$B/worktrees/wp-5560/'
new='$B/wp-5560-probes/bin/kiln++'; main='$B/bin/main-301d44dbb/kiln++'
ch=0; n=0
base=set(subprocess.run(['git','ls-tree','--name-only','301d44dbb','tests/conformance/written_refs/'],cwd=R,capture_output=True,text=True).stdout.split())
for f in sorted(glob.glob(R+'tests/conformance/written_refs/*.cpp')):
    r=f[len(R):]; s=open(f).read(8000)
    fl=[x for m in re.finditer(r'^//@ *args: *(.*)',s,re.M) for x in m.group(1).split() if '%' not in x and 'kiln' not in x and '-fsyntax' not in x]
    m=re.search(r'^//@ *std: *(\S+)',s,re.M); std='-std='+(m.group(1).split(',')[0] if m else 'c++26')
    def run(k):
        p=subprocess.run([k,'-fsyntax-only','-w','-fkiln-written-ref-keys','-fkiln-dump-written-ref-census',std,*fl,r],cwd=R,capture_output=True,text=True)
        return [l for l in (p.stdout+p.stderr).splitlines() if l.startswith('census-')]
    b=run(new); n+=1
    if r not in base:
        print('NEW',r); [print('   ',l) for l in b if re.search('extent-drops|spec-miss|uncert|kind=',l)]
        continue
    a=run(main)
    if a!=b:
        ch+=1; print('CHANGED',r); print('\n'.join('  -'+l for l in a if l not in b)); print('\n'.join('  +'+l for l in b if l not in a))
print(n,'files',ch,'changed')
