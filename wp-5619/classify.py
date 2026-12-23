import sys, collections
T=collections.Counter(); F=collections.defaultdict(set); ex={}
for l in open(sys.argv[1]):
    if l.startswith('NOREPORT'): continue
    f,err,name,fn,which,at,flags=l.rstrip('\n').split('\t')
    fl=set(flags.split())
    src=open('$B/worktrees/wp-5619/tests/conformance/'+f,errors='replace').read()
    exp='template for' in src
    n=name.rstrip('0123456789') if name.startswith('__') else name
    if n.startswith('__kiln_elem') or ('meta.define.static' in f and n in('__range','__begin','__end') and not exp): c='thunk'
    elif exp and n=='__end' : c='expansion __end'
    elif exp and n=='__iter': c='expansion __iter'
    elif exp and (n=='__u'): c='expansion __u'
    elif exp and name=='<unnamed>': c='expansion decomposition'
    elif exp and n in('__range','__begin'): c='expansion '+n
    else: c='OTHER '+(' '.join(sorted(fl)) or '-')
    T[(c,err)]+=1; F[(c,err)].add(f); ex.setdefault((c,err),[]).append((f,name,fn,which,at))
for k,v in sorted(T.items(), key=lambda x:(x[0][1],-x[1])): print(k[1],v,len(F[k]),k[0])
if len(sys.argv)>2:
    for k in ex:
        if k[0].startswith('OTHER') and k[1]==sys.argv[2]:
            print('==',k)
            for e in ex[k][:int(sys.argv[3])]: print('   ',*e)
