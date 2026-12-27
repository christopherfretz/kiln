// The operands of `^^` in a module unit whose image carries every
// declaration (WP-5560, spec/ast.md §18.4.1, §18.10.2). A variable of type
// `std::meta::info` is not carried, and one such variable leaves the unit
// without an image: the operands stand in array bounds.
export module reflect_operand_image_mod;
export {
int f(); extern int v; int hidden();
namespace n { int x(); int hidden(); extern int inner[sizeof(^^hidden)]; }
struct S { int a; ~S(); }; template <class T> struct CT { }; template <class T> concept C = true;
template <class T> int ft();
extern int hf[sizeof(^^f)], hv[sizeof(^^v)], hn[sizeof(^^n)], ha[sizeof(^^S::a)], hs[sizeof(^^S)];
extern int ht[sizeof(^^CT)], hc[sizeof(^^C)], hq[sizeof(^^n::x)], hd[sizeof(^^S::~S)], hi[sizeof(^^ft<int>)];
}
