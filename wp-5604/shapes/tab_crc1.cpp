struct Tab{unsigned v[256];};
constexpr Tab make(unsigned p){Tab t{};for(unsigned i=0;i<256;i++){unsigned c=i;for(int k=0;k<8;k++)c=c&1?(c>>1)^p:c>>1;t.v[i]=c;}return t;}
extern const Tab a;const Tab a=make(0xEDB88320u);
#include <string>
#include <vector>
