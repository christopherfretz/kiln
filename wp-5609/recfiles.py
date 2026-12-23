import sys,re,collections
# recfiles.py stk total(M): samples whose stack passes a record-module function (not a closure-taking wrapper), by function
f,T=sys.argv[1],float(sys.argv[2]); P=re.compile(r'(written|performer|marks|extent|clause|odr_use|decl_order|record|provenance|fn_names|builtin_lit|static_init|reach|late_|ledger|account|census|lookup_marks|udir|adl_)')
c=collections.Counter(); se=collections.Counter(); t=0; any_=0; allin=collections.Counter()
for l in open(f):
    t+=1; seen=False; s=set()
    for i,y in enumerate(l.rstrip('\n').split(';')):
        fn,_,loc=y.partition('@'); m=re.match(r'(kiln_\w+/src/.*)\.rs:(\d+)',loc)
        if not m or not P.search(m[1]): continue
        n=fn.split('::')[-1]
        if 'closure' in fn: n=fn.split('::')[-2]+'{}'
        if n.startswith(('with_','in_','without_')) or n.endswith('{}') and 'with_' in n: continue
        s.add(m[1]+' '+n)
        if not seen: c[m[1]+' '+n]+=1; seen=True
    any_+=seen
    for k in s: allin[k]+=1
print(f,'any %.0fM of %.0fM'%(any_*T/t,T))
for k,n in c.most_common(32): print('%6.0fM leafmost, %5.0fM incl  %s'%(n*T/t,allin[k]*T/t,k))
