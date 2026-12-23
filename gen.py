# Same satisfaction key, two answers: writes the units, runs the compiler, prints the shared keys.
import subprocess,re,sys
comp=sys.argv[1:]
L='[](auto) { struct L { static constexpr bool f(int) requires (T::v) { return true; } static constexpr bool f(...) { return false; } }; return L::f(0); }(0)'
kinds={
'concept':f'template<class T> concept C = {L};\ntemplate<C T> int d(T *);',
'partial':f'template<class T> struct P {{ static constexpr int n = 1; }};\ntemplate<class T> requires ({L}) struct P<T> {{ static constexpr int n = 4; }};\ntemplate<class T> char (&d(T *))[P<T>::n];',
'default_arg':f'template<class T, bool B = {L}> char (&d(T *))[B + 1];',
'function':f'template<class T> requires ({L}) int d(T *);',
}
for k,b in kinds.items():
    got={}
    for X in 'SN':
        f=f'{k}_{X}.cpp'
        open(f,'w').write('struct S { static constexpr bool v = true; };\nstruct N { static constexpr bool v = false; };\n'+b+f'\ntemplate<class T> char d(const T *);\nint a[sizeof(d(({X} *)nullptr))];\n')
        r=subprocess.run(comp+['-std=c++20','-fsyntax-only','-fkiln-written-ref-keys','-fkiln-dump-written-refs',f],capture_output=True,text=True)
        o=r.stdout+r.stderr
        for m in re.findall(r'^keys\s+(key=sat:.*? rows=.*)$',o,re.M):
            got.setdefault(m.split(' rows=')[0],{})[X]=('unsatisfied' if ' unsatisfied' in m else 'satisfied')+' cert='+re.search(r'cert=(\d)',m).group(1)
        if r.returncode: print(k,X,'rc',r.returncode)
    n=0
    for key,v in got.items():
        if len(v)==2 and v['S']!=v['N']:
            n+=1; print(f'{k}\n  {key}\n  T=S: {v["S"]}\n  T=N: {v["N"]}')
    if not n: print(f'{k}\n  no shared key with two answers')
