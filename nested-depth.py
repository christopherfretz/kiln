# usage: gend.py <depth> <accesses>; compile the output with -S -emit-llvm
import sys
d,u=int(sys.argv[1]),int(sys.argv[2])
o='struct X { int m; };\nstruct P0 { X *x; X *operator->() const { return x; } };\n'
for i in range(1,d): o+='struct P%d { P%d q; P%d operator->() const { return q; } };\n'%(i,i-1,i-1)
o+='int f(P%d &p) { int r = 0;\n'%(d-1)+'r += p->m;\n'*u+'return r; }\n'
print(o)
