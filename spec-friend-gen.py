"""forms of a friend declaration that names a specialization of a function template with an attribute"""
A={'constructor':'__attribute__((constructor))','const':'__attribute__((const))','weak':'__attribute__((weak))','section':'__attribute__((section("zork")))','label':''}
SPEC={'declared':('template<> int probe<int>();','template<> int probe<int>() { n = 50; return 1; }',''),
'implicit':('template<class U> int probe() { n = 50; return 1; }','',' if (n == 1) probe<int>();'),
'explicit-inst':('template<class U> int probe() { n = 50; return 1; }','template int probe<int>();','')}
for a,t in A.items():
  for w in('int','T'):
    for s,(b,d,u) in SPEC.items():
      for ns in('legacy','acme'):
        lab=' __asm__("lab")' if a=='label' else ''
        open(f'{a}-{"written" if w=="int" else "dependent"}-{s}-{ns}.cpp','w').write(f'''inline int n = 7;
template<class U> int probe();
{b}
template<class T> struct K {{ friend {t} int probe<{w}>(){lab}; }};
int touch(...);
namespace acme {{ int touch(const K<int> &); }}
namespace {ns} {{ struct E {{ int v; }}; }}
constexpr int x = sizeof(touch({ns}::E{{}}));
{d}
int main() {{{u} return n; }}
'''.replace('{{','{'))
