struct Big{unsigned char v[4000000];};constexpr Big mk(){Big b{};b.v[7]=1;return b;}
Big a=mk();
#include <string>
#include <vector>
