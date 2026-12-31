struct $_0{static constexpr int v=3;}; static auto aa=[]{return 1;}; static auto bb=[]{return 2;};
using A=decltype(aa); using B=decltype(bb);
template<class T> static constexpr int t(){return 1;}
template<class T> static int h(){return T{}();} template<> int h<$_0>(){return 3;}
namespace n { int k=h<A>(); }
namespace n { enum Q{q=t<B>()}; int g(){return h<B>();} }
int main(){return h<$_0>()*100+n::g()*10+n::k;}
