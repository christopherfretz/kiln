// [temp.inst]/5, [dcl.fct.default]: neither use of nullptr needs a
// destructor body in this unit. Reduced from public code.
#include <memory>
class Builder;
void declare_only(std::unique_ptr<Builder> b = nullptr);
struct H { std::unique_ptr<Builder> p = nullptr; H(); ~H(); };
