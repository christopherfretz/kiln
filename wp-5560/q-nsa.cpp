namespace q { namespace n { int x; } }
namespace a = q::n;
namespace b = [: ^^q::n :];
using namespace [: ^^q::n :];
using namespace q::n;
