#include "d.h"
namespace legacy{ struct E:B{}; }
int x=sizeof(hit(legacy::E{},0));
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return sl<int>(); }
