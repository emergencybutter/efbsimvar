import {
  GamepadUiComponent,
  GamepadUiComponentProps,
} from "@efb/efb-api";
import { FSComponent, VNode } from "@microsoft/msfs-sdk";

export interface ActionButtonProps extends GamepadUiComponentProps {
  onClick: (event?: MouseEvent) => void;
}

/**
 * Interactive button for MSFS 2024 EFB views.
 */
export class ActionButton extends GamepadUiComponent<
  HTMLButtonElement,
  ActionButtonProps
> {
  private readonly handleClick = (event: MouseEvent): void => {
    if (this.disabled.get()) {
      return;
    }
    event.stopPropagation();
    this.props.onClick(event);
  };

  public onAfterRender(node: VNode): void {
    super.onAfterRender(node);
    this.gamepadUiComponentRef.instance.addEventListener(
      "click",
      this.handleClick
    );
  }

  public onButtonAPressed(): void {
    if (!this.disabled.get()) {
      this.props.onClick();
    }
    super.onButtonAPressed();
  }

  public destroy(): void {
    this.gamepadUiComponentRef.instance.removeEventListener(
      "click",
      this.handleClick
    );
    super.destroy();
  }

  public render(): VNode {
    return (
      <button ref={this.gamepadUiComponentRef} type="button">
        {this.props.children}
      </button>
    );
  }
}
