module;
namespace { inline void anonymous() { int other_unit(int); } }
void global_block() { int in_global(int); }
export module be_o;
export import :part;
void hidden() {
  extern int v;
  extern int w;
  int kind(int);
  int klass(int);
  int concept_(int);
  int en(int);
  int redecl(int);
  int block(int);
}
export namespace n {
template <class T> struct Set { friend int hook(T); };
template <class T> struct Def { friend int hookdef(T) { return 5; } };
template <class T> struct Part { friend int in_part(T); };
template <class T> struct Global { friend int in_global(T); };
}
