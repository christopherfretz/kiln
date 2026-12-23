import json,collections,sys,re
for f in sys.argv[1:]:
    R=[json.loads(l) for l in open(f)]; c=collections.Counter(); why=collections.Counter(); d=[]; n=0
    for r in R:
        if r.get('none'): c['no-proto (driver refused / crash)']+=1; continue
        rdy='ready=true' in r['head']; ok='errors=0' in r['head']
        c['ready' if rdy else 'not-ready','clean' if ok else 'errors']+=1
        if not rdy: why[re.search('why=(.*?) errors',r['head']).group(1),ok]+=1; continue
        n+=r['n']
        for m in('trace','inplace','ineot','copy'):
            if m in r:
                x=r[m]; c[m,'list-same' if x['same'] else 'list-DIFF','diag-same' if x['diag'] else 'diag-DIFF','clean' if ok else 'errors',x['rc']==r['rc']]+=1
                if not x['same'] or not x['diag'] or x['rc']!=r['rc']: d.append((m,r['name'],x['same'],x['diag'],x['rc'],r['rc']))
        if 'trace' in r:
            h=r['trace']['head']; c['tree',re.findall(r'[a-z-]*-same=\w+',h)[0],*re.findall(r'(?:ast-dump|tables)-same=\w+',h)]+=1
            m=re.search(r'sizes (.*) -> (.*)',h)
            if m:
                a=dict(x.split('=') for x in m[1].split()); b=dict(x.split('=') for x in m[2].split())
                g=tuple(k for k in a if a[k]!=b[k]); c['grew',g]+=1
                if set(g)-{'consts'}: d.append(('grew',r['name'],m[0]))
            e=re.search('errors=(\d+)',h),re.search(r'after errors=(\d+)',h)
            if e[1] and e[0][1]!=e[1][1]: d.append(('new errors',r['name']))
    print(f,len(R),'facts',n); [print('  ',v,k) for k,v in c.most_common()]; print('  why',why.most_common(20)); [print('   ',x) for x in d[:30]]; print('  total noted',len(d))
