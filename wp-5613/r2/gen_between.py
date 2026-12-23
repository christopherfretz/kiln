import os,re
D='matrix'; O='between'; os.makedirs(O,exist_ok=True); n=0
for f in sorted(os.listdir(D)):
    if '-twice' not in f: continue
    L=open(f'{D}/{f}').read().splitlines(); out=[]; done=False
    for i,l in enumerate(L):
        out.append(l)
        if not done and re.search(r'\b(a0|b0)\b',l):
            g=re.sub(r'\bS\b','Good',l).replace('a0','a7').replace('b0','b7').replace('h0','h7')
            if 'h0' in L[i-1]: out.append(L[i-1].replace('h0','h7'))
            out.append(g); done=True
    assert done,f
    j=next(i for i,l in enumerate(out) if re.match(r'struct S\b',l)); out.insert(j+1,'struct Good { int size; int nope; using type = Good; };')
    open(f'{O}/{f}','w').write('\n'.join(out)+'\n'); n+=1
print(n)
