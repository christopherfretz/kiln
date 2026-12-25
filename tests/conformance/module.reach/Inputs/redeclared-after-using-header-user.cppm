module;
#include "redeclared-after-using-class.h"
export module redeclared_header_user;
export inline int through_x() { return D().m(0); }
