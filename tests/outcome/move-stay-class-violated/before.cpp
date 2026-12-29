namespace old::pkg {
namespace detail { struct Keep { int read() { return 9; } }; }
namespace { using detail::Keep; }
int use(Keep* p) { return p->read(); }
}
