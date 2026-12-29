namespace old::pkg {
namespace detail { struct Keep; }
namespace { namespace access = detail; }
int use(access::Keep*) { return 7; }
}
