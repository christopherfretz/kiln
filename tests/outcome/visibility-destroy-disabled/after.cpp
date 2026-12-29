struct T { ~T(); };
[[clang::no_destroy]] T a;
