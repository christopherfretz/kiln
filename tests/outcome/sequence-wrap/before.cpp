namespace old { inline int h() { return 1; } }
namespace old {
int a() { return h(); }
int stay() { return h() + a(); }
int b() { return stay() + a(); }
}
int use() { return old::a() + old::stay() + old::b(); }
