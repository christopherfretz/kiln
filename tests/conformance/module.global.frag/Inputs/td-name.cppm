module;
#define NAME get_a
#define TAG tag_a
#define VALUE 1
#include "td-name.inc"
export module td_name;
export int from_module() { return get_a() * 10 + sizeof(tag_a); }
