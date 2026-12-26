package com.xvpfoundation.xvp.reference

import org.jetbrains.dokka.CoreExtensions
import org.jetbrains.dokka.base.DokkaBase
import org.jetbrains.dokka.base.signatures.SignatureProvider
import org.jetbrains.dokka.links.DRI
import org.jetbrains.dokka.model.Annotations
import org.jetbrains.dokka.model.DClass
import org.jetbrains.dokka.model.DClasslike
import org.jetbrains.dokka.model.DEnum
import org.jetbrains.dokka.model.DEnumEntry
import org.jetbrains.dokka.model.DFunction
import org.jetbrains.dokka.model.DModule
import org.jetbrains.dokka.model.DObject
import org.jetbrains.dokka.model.DProperty
import org.jetbrains.dokka.model.DTypeAlias
import org.jetbrains.dokka.model.Documentable
import org.jetbrains.dokka.model.InheritedMember
import org.jetbrains.dokka.model.ObviousMember
import org.jetbrains.dokka.model.PrimaryConstructorExtra
import org.jetbrains.dokka.model.StringValue
import org.jetbrains.dokka.model.WithConstructors
import org.jetbrains.dokka.model.doc.A
import org.jetbrains.dokka.model.doc.B
import org.jetbrains.dokka.model.doc.Br
import org.jetbrains.dokka.model.doc.CodeBlock
import org.jetbrains.dokka.model.doc.CodeInline
import org.jetbrains.dokka.model.doc.Constructor
import org.jetbrains.dokka.model.doc.Description
import org.jetbrains.dokka.model.doc.DocTag
import org.jetbrains.dokka.model.doc.DocumentationLink
import org.jetbrains.dokka.model.doc.Em
import org.jetbrains.dokka.model.doc.I
import org.jetbrains.dokka.model.doc.Li
import org.jetbrains.dokka.model.doc.Ol
import org.jetbrains.dokka.model.doc.P
import org.jetbrains.dokka.model.doc.Param
import org.jetbrains.dokka.model.doc.Pre
import org.jetbrains.dokka.model.doc.Property
import org.jetbrains.dokka.model.doc.Return
import org.jetbrains.dokka.model.doc.Strong
import org.jetbrains.dokka.model.doc.TagWrapper
import org.jetbrains.dokka.model.doc.Text
import org.jetbrains.dokka.model.doc.Throws
import org.jetbrains.dokka.model.doc.Ul
import org.jetbrains.dokka.model.properties.WithExtraProperties
import org.jetbrains.dokka.model.withDescendants
import org.jetbrains.dokka.pages.ContentBreakLine
import org.jetbrains.dokka.pages.ContentDRILink
import org.jetbrains.dokka.pages.ContentNode
import org.jetbrains.dokka.pages.ContentText
import org.jetbrains.dokka.pages.ModulePageNode
import org.jetbrains.dokka.pages.RootPageNode
import org.jetbrains.dokka.pages.SymbolContentKind
import org.jetbrains.dokka.pages.TextStyle
import org.jetbrains.dokka.plugability.DokkaContext
import org.jetbrains.dokka.plugability.DokkaPlugin
import org.jetbrains.dokka.plugability.DokkaPluginApiPreview
import org.jetbrains.dokka.plugability.PluginApiPreviewAcknowledgement
import org.jetbrains.dokka.plugability.plugin
import org.jetbrains.dokka.plugability.querySingle
import org.jetbrains.dokka.renderers.Renderer

/** Takes the place of the HTML pages of Dokka. */
public class ReferencePlugin : DokkaPlugin() {
    private val base by lazy { plugin<DokkaBase>() }

    /** Writes `reference.json`. */
    public val writer: org.jetbrains.dokka.plugability.Extension<Renderer, *, *> by extending {
        CoreExtensions.renderer providing ::ReferenceWriter override base.htmlRenderer
    }

    @DokkaPluginApiPreview
    override fun pluginApiPreviewAcknowledgement(): PluginApiPreviewAcknowledgement = PluginApiPreviewAcknowledgement
}

/** The same form that `script/reference.mjs` makes of the other SDKs. */
private class ReferenceWriter(private val context: DokkaContext) : Renderer {
    private val signatures: SignatureProvider = context.plugin<DokkaBase>().querySingle { signatureProvider }
    private val symbols = mutableListOf<Map<String, Any?>>()

    override fun render(root: RootPageNode) {
        val module = root.withDescendants().filterIsInstance<ModulePageNode>().first().documentables.first() as DModule
        for (group in module.packages) {
            group.classlikes.forEach { visit(it, null) }
            group.typealiases.forEach { add(it, null, "typealias") }
            // Extensions of our own types and functions such as composables stand beside the types.
            group.functions.forEach { add(it, null, "function") }
            group.properties.forEach { add(it, null, "property") }
        }
        val file = context.configuration.outputDir.resolve("reference.json")
        file.parentFile.mkdirs()
        file.writeText(json(symbols))
    }

    private fun visit(type: DClasslike, parent: DRI?) {
        val declared = type as Documentable
        val kind = when {
            type is DObject -> "object"
            type is DEnum -> "enum"
            type is DClass -> "class"
            else -> type::class.simpleName!!.removePrefix("D").lowercase() // interface, annotation
        }
        add(declared, parent, kind)
        if (type is WithConstructors) {
            type.constructors.forEach { add(it, declared.dri, "constructor", type) }
        }
        if (type is DEnum) type.entries.forEach { add(it, declared.dri, "case") }
        type.properties.forEach { add(it, declared.dri, "property", type) }
        type.functions.forEach { add(it, declared.dri, "function") }
        type.classlikes.forEach { visit(it, declared.dri) }
    }

    private fun add(item: Documentable, parent: DRI?, kind: String, owner: Documentable? = null) {
        val extra = (item as? WithExtraProperties<*>)?.extra?.allOfType<Any>().orEmpty()
        // `equals` of a data class and what comes from a type of somebody else say nothing about ours.
        if (extra.any { it is ObviousMember }) return
        if (extra.filterIsInstance<InheritedMember>().any { member -> member.inheritedFrom.values.any { it != null } }) return
        val tags = item.documentation.values.flatMap { it.children }
        val about = owner?.documentation?.values?.flatMap { it.children }.orEmpty()
        val primary = extra.any { it is PrimaryConstructorExtra }
        // KDoc of a class describes its first constructor and its properties, too.
        val text = tags.filterIsInstance<Description>().map(::markdown)
            .ifEmpty { if (primary) about.filterIsInstance<Constructor>().map(::markdown) else emptyList() }
            .ifEmpty {
                if (kind != "property") return@ifEmpty emptyList()
                about.filter { it is Property && it.name == item.name || it is Param && it.name == item.name }.map(::markdown)
            }
        val params = (tags + if (primary) about else emptyList()).filterIsInstance<Param>()
            .filter { param -> item !is DFunction || item.parameters.any { it.name == param.name } || item.generics.any { it.name == param.name } }
            .map { mapOf("name" to it.name, "text" to markdown(it)) }.distinctBy { it["name"] }
        val deprecated = extra.filterIsInstance<Annotations>().flatMap { it.directAnnotations.values.flatten() }
            .firstOrNull { it.dri.classNames == "Deprecated" }
        symbols += buildMap {
            put("id", item.dri.toString())
            put("parent", parent?.toString())
            put("name", if (kind == "constructor") owner?.name else item.name)
            put("kind", kind)
            put("package", item.dri.packageName)
            put("declaration", declaration(item))
            put("text", text.joinToString("\n\n"))
            if (params.isNotEmpty()) put("params", params)
            tags.filterIsInstance<Return>().firstOrNull()?.let { put("returns", markdown(it)) }
            tags.filterIsInstance<Throws>().ifEmpty { null }?.let { list ->
                put("throws", list.map { mapOf("name" to it.name.substringAfterLast('.'), "text" to markdown(it)) })
            }
            if (deprecated != null) put("deprecated", (deprecated.params["message"] as? StringValue)?.value.orEmpty())
        }
    }

    /** The parts of a declaration, each with the symbol that it names, if it names one. */
    private fun declaration(item: Documentable): List<List<String>> {
        val parts = mutableListOf<List<String>>()
        fun take(node: ContentNode, link: DRI?) {
            when (node) {
                is ContentText -> parts += if (link == null) listOf(node.text) else listOf(node.text, link.toString())
                is ContentBreakLine -> parts += listOf("\n")
                is ContentDRILink -> node.children.forEach { take(it, node.address) }
                else -> {
                    node.children.forEach { take(it, link) }
                    // Annotations stand on a line of their own.
                    if (TextStyle.Block in node.style && node.dci.kind !is SymbolContentKind) parts += listOf("\n")
                }
            }
        }
        signatures.signature(item).forEachIndexed { at, node ->
            if (at > 0) parts += listOf("\n")
            take(node, null)
        }
        return parts
    }

    private fun markdown(tag: TagWrapper): String = markdown(tag.root).trim()

    private fun markdown(tag: DocTag): String {
        val inside = tag.children.joinToString("") { markdown(it) }
        return when (tag) {
            is Text -> tag.body
            is P -> "$inside\n\n"
            is Br -> "\n"
            is DocumentationLink -> "[$inside](ref:${tag.dri})"
            is A -> "[$inside](${tag.params["href"]})"
            is CodeInline -> "`$inside`"
            is CodeBlock, is Pre -> "```\n${inside.trim('\n')}\n```\n\n"
            is B, is Strong -> "**$inside**"
            is I, is Em -> "*$inside*"
            is Ul -> tag.children.joinToString("") { "- ${markdown(it).trim().replace("\n", "\n  ")}\n" } + "\n"
            is Ol -> tag.children.withIndex().joinToString("") { (at, item) -> "${at + 1}. ${markdown(item).trim().replace("\n", "\n   ")}\n" } + "\n"
            is Li -> inside
            else -> inside
        }
    }
}

private fun json(value: Any?): String = when (value) {
    null -> "null"
    is Map<*, *> -> value.entries.joinToString(",", "{", "}") { (name, item) -> json(name) + ":" + json(item) }
    is Iterable<*> -> value.joinToString(",", "[", "]") { json(it) }
    else -> buildString {
        append('"')
        for (letter in value.toString()) {
            if (letter == '"' || letter == '\\') append('\\')
            if (letter < ' ') append("\\u%04x".format(letter.code)) else append(letter)
        }
        append('"')
    }
}
