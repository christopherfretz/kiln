export module im;
export {
int f(); extern int v; int hidden();
namespace n { int x(); int hidden(); extern int inner[sizeof(^^hidden)]; }
struct S { int a; }; template <class T> struct CT { }; template <class T> concept C = true;
extern int hf[sizeof(^^f)], hv[sizeof(^^v)], hn[sizeof(^^n)], ha[sizeof(^^S::a)], hs[sizeof(^^S)], ht[sizeof(^^CT)], hc[sizeof(^^C)], hq[sizeof(^^n::x)];
}
