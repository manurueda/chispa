/* The preprocessor writes the name that the compiler was given, and Cargo starts the script in the folder of the crate. */
const char *where_it_was(void) { return __FILE__; }
