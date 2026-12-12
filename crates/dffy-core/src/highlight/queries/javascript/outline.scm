; Constructors and `#private` methods, for JavaScript and, before its own
; patterns, TypeScript.

(class_declaration
  name: (_) @container
  body: (class_body
    (method_definition name: (private_property_identifier) @name) @definition.method))

(class_declaration
  name: (_) @container
  body: (class_body
    (method_definition name: (property_identifier) @name) @definition.method)
  (#eq? @name "constructor"))

; What a module exports under no name of its own: `export default` followed
; by anything but a named function or class, and `module.exports = function`.
; An object's functions are listed in its place.

(export_statement
  "default" @name
  value: [(arrow_function) (function_expression) (generator_function)]) @definition.function

(export_statement "default" @name value: (class)) @definition.class

(export_statement
  "default" @name
  value: (_) @value
  (#not-match? @value "^[{]")) @definition.constant

(export_statement
  "default"
  value: (object [
    (method_definition name: (property_identifier) @name) @definition.method
    (pair
      key: (property_identifier) @name
      value: [(arrow_function) (function_expression)]) @definition.method
  ]))

(expression_statement
  (assignment_expression
    left: (member_expression
      object: (identifier) @module
      property: (property_identifier) @name)
    right: [(arrow_function) (function_expression)])
  (#eq? @module "module")
  (#eq? @name "exports")) @definition.function

(expression_statement
  (assignment_expression
    left: (member_expression
      object: (identifier) @module
      property: (property_identifier) @exports)
    right: (object [
      (method_definition name: (property_identifier) @name) @definition.method
      (pair
        key: (property_identifier) @name
        value: [(arrow_function) (function_expression)]) @definition.method
    ]))
  (#eq? @module "module")
  (#eq? @exports "exports"))
