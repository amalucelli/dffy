; What an `extern` block declares.

(foreign_mod_item
  body: (declaration_list [
    (function_signature_item name: (identifier) @name) @definition.function
    (static_item name: (identifier) @name) @definition.static
  ]))
