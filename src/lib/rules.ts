// Permission rules for tools an employee was blocked on. Mirrors `claude::mcp_server_rule` in the backend.

const MCP_TOOL = /^mcp__(.+?)__(.+)$/;

/** The rule that allows every tool of an MCP server: `mcp__claude-in-chrome__*` for
 *  `mcp__claude-in-chrome__javascript_tool`. `null` for a tool that is not an MCP tool. */
export function mcpServerRule(tool: string): string | null {
  const m = MCP_TOOL.exec(tool);
  return m ? `mcp__${m[1]}__*` : null;
}

/** A readable name for the server behind an MCP tool: "Microsoft 365" for `mcp__claude_ai_Microsoft_365__x`. */
export function mcpServerName(tool: string): string | null {
  const m = MCP_TOOL.exec(tool);
  if (!m) return null;
  const name = m[1].replace(/^claude_ai_/, "").replace(/[_-]+/g, " ").trim();
  return name === "claude in chrome" ? "Chrome" : name || m[1];
}

/** The tool as a person would say it: "javascript_tool" for `mcp__claude-in-chrome__javascript_tool`. */
export function toolName(tool: string): string {
  const m = MCP_TOOL.exec(tool);
  return m ? m[2] : tool;
}

/** What a rule lets an employee do, in words. A command can start any other program, so allowing one is said for what
 *  it is: your own access to the computer. */
export function ruleWords(rule: string): string {
  const [, tool, of] = /^(\w+)\((.+)\)$/s.exec(rule) ?? ["", rule, ""];
  const files = !of ? "any file on this computer" : of.endsWith("/**") ? "every file in this folder" : "this file, and no other";
  switch (tool) {
    case "Bash": return `Any command${of ? ` that starts with ${of.replace(/:\*$/, "")}` : ""}, with the same access to this computer as you`;
    case "Write":
    case "NotebookEdit":
    case "Edit": return `${of ? "Reading, changing or deleting" : "Changing"} ${files}`;
    case "Read": return `Reading ${files}`;
    case "Skill": return of ? "Using this skill, and no other" : "Using any skill";
    case "WebFetch": return of ? `Opening any page on ${of.replace(/^domain:/, "")}` : "Opening any page on the web";
    default: return rule.endsWith("__*") ? `Using every ${mcpServerName(rule)} tool` : "Any use of this tool";
  }
}
