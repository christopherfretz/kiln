import re
o=open('$B/wp-5687-probes/cost.list','w')
for l in open('$B/wp-5604-probes/allstd.list'):
    n,a=l.rstrip('\n').split('\t')[:2]
    if 'c++23' in a: o.write(f'{n}\t{a}\n')
for l in open('$B/wp-5604-probes/unitsall.list'):
    n,a=l.rstrip('\n').split('\t')[:2]
    if n in('3p-gtest-all','VirtualFileSystem','FileCheck-FileCheck'): o.write(f'{n}\t{a}\n')
