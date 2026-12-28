// The functions after-block-declaration-late-call-uncompleted-run.cpp calls.
struct Token {};
namespace by_lambda { int ready(Token) { return 7; } }
namespace by_deduced_template { int ready(Token) { return 7; } }
namespace by_abbreviated_template { int ready(Token) { return 7; } }
namespace by_member { int ready(Token) { return 7; } }
namespace by_local_class { int ready(Token) { return 7; } }
namespace by_function { int ready(Token) { return 7; } }
namespace by_int_template { int ready(Token) { return 7; } }
