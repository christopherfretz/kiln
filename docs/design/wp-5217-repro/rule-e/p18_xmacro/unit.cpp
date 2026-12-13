#define OP(n) void n();
#include "ops.def"
#undef OP
namespace tags {
#define OP(n) struct n##_tag {};
#include "ops.def"
#undef OP
}
