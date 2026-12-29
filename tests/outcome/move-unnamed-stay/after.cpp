namespace old::pkg::detail { struct Keep; }
namespace app::pkg {
namespace { namespace access = old::pkg::detail; }
int use(access::Keep*) { return 7; }
}
