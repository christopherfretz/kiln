namespace old { inline int h() { return 1; } }
namespace app {
int a() { return old::h(); }
}
namespace old {
int stay() { return h() + app::a(); }
}
namespace app {
int b() { return old::stay() + a(); }
}
int use() { return app::a() + old::stay() + app::b(); }
