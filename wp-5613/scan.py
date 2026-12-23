import sys,re,collections
# usage: scan.py dump... : report (A) failed keys with a trapped diagnostic as reason and no 'failed' root slot;
# (B) keys with unaccounted-silent operator
def keyname(l):
    # key text up to the attribute; keys may contain spaces
    m=re.match(r"keys  key=(.*?) (rows=|root\[|fail=|place=|unaccounted-|reqfail|delegate|deleg|not-reached|after-failure|extent|spelling|discarded|evidence|attempt|alias|order|census)",l)
    return (m.group(1),l[len("keys  key=")+len(m.group(1))+1:]) if m else (None,None)
def scan(p):
    keys=collections.OrderedDict()
    for l in open(p,errors='replace'):
        l=l.rstrip('\n')
        if not l.startswith('keys  key='): continue
        k,r=keyname(l)
        if k is None: continue
        d=keys.setdefault(k,{'root':[],'fail':None,'silent':[],'head':''})
        if r.startswith('rows='): d['head']=r
        elif r.startswith('fail='): d['fail']=r
        elif r.startswith('root['): d['root'].append(r)
        elif r.startswith('unaccounted-silent'): d['silent'].append(r)
    return keys
if __name__=='__main__':
    for p in sys.argv[1:]:
        for k,d in scan(p).items():
            if d['fail'] and 'failed' in d['head'] and d['fail'].startswith('fail=sema') and d['root'] and not any(r.endswith('=failed') for r in d['root']):
                print('B',p.split('/')[-1],k,d['head'],'|',d['fail'],'|',' ; '.join(d['root']))
            for s in d['silent']:
                if 'operator' in s: print('A',p.split('/')[-1],k,d['head'],'|',d['fail'],'|',s)
